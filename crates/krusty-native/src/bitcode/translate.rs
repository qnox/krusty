//! Turns the helpers of a decoded LLVM module into a relocatable object for a native target.
//!
//! Only the helpers asked for, and what they call inside the module, are translated. A helper whose
//! body or signature uses something this translator does not read is an error that names it, never
//! a partial object: a cinterop library carries hundreds of helpers and a program reaches a few.

mod emit;

use super::module::{
    ConstantValue, Function, Instruction, Module, Type, TypeId, ValueId, ValueKind,
};
use crate::codegen::isa_for;
use crate::NativeTarget;
use cranelift_codegen::ir::{types, AbiParam, InstBuilder, Signature, Type as ClifType};
use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module as _};
use cranelift_object::{ObjectBuilder, ObjectModule};
use emit::{value_type, Lowering};
use std::collections::HashMap;
use std::fmt;

/// Why a helper could not be translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateError {
    /// The helper the failure belongs to; empty when it belongs to the request as a whole.
    pub helper: String,
    pub reason: String,
}

impl fmt::Display for TranslateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.helper.is_empty() {
            write!(f, "cannot translate LLVM bitcode: {}", self.reason)
        } else {
            write!(
                f,
                "cannot translate the C helper `{}`: {}",
                self.helper, self.reason
            )
        }
    }
}

impl std::error::Error for TranslateError {}

fn fail<T>(helper: &str, reason: impl Into<String>) -> Result<T, TranslateError> {
    Err(TranslateError {
        helper: helper.to_string(),
        reason: reason.into(),
    })
}

/// A helper to translate: the module's function and the symbol the object defines it as. They are
/// the same name unless the library reaches the function through another one, as a stub-mode
/// cinterop library does (the global that points at the wrapper is the name a call binds to).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Helper<'a> {
    pub function: &'a str,
    pub symbol: &'a str,
}

impl<'a> Helper<'a> {
    /// A helper defined under its own name.
    pub fn named(function: &'a str) -> Self {
        Self {
            function,
            symbol: function,
        }
    }
}

/// A relocatable object defining `helpers` (and what they call that the module defines), with every
/// other function they call left as an undefined symbol for the link to resolve.
pub fn translate(
    module: &Module,
    helpers: &[Helper<'_>],
    target: NativeTarget,
) -> Result<Vec<u8>, TranslateError> {
    let isa = isa_for(target, true).map_err(|error| TranslateError {
        helper: String::new(),
        reason: error.to_string(),
    })?;
    let builder = ObjectBuilder::new(
        isa.clone(),
        "bitcode_helpers.o",
        cranelift_module::default_libcall_names(),
    )
    .map_err(|error| TranslateError {
        helper: String::new(),
        reason: format!("object builder ({error})"),
    })?;
    let mut translation = Translation {
        module,
        isa,
        object: ObjectModule::new(builder),
        ids: HashMap::new(),
        symbols: HashMap::new(),
        queue: Vec::new(),
    };
    let mut requested = Vec::new();
    let mut forwards = Vec::new();
    for helper in helpers {
        let Some(index) = module
            .functions
            .iter()
            .position(|function| function.name == helper.function)
        else {
            return fail(helper.function, "the library has no such function");
        };
        match translation.symbols.entry(index) {
            // Several globals point at one function: it is defined under the first name, and each
            // other name forwards to it.
            std::collections::hash_map::Entry::Occupied(_) => {
                forwards.push((index, helper.symbol.to_string()));
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(helper.symbol.to_string());
                requested.push(index);
            }
        }
    }
    for index in requested {
        translation.require(index, true)?;
    }
    while let Some(index) = translation.queue.pop() {
        translation.define(index)?;
    }
    for (index, symbol) in forwards {
        translation.forward(index, &symbol)?;
    }
    translation
        .object
        .finish()
        .emit()
        .map_err(|error| TranslateError {
            helper: String::new(),
            reason: format!("object emission ({error})"),
        })
}

struct Translation<'a> {
    module: &'a Module,
    isa: OwnedTargetIsa,
    object: ObjectModule,
    ids: HashMap<usize, FuncId>,
    /// The symbol a function is defined or called as, where it is not its own name.
    symbols: HashMap<usize, String>,
    /// Functions declared but not yet given a body.
    queue: Vec<usize>,
}

impl Translation<'_> {
    fn clif_type(&self, helper: &str, ty: TypeId) -> Result<Option<ClifType>, TranslateError> {
        Ok(match self.module.type_of(ty) {
            Type::Void => None,
            Type::Integer(32) => Some(types::I32),
            Type::Integer(64) => Some(types::I64),
            Type::Pointer => Some(self.isa.pointer_type()),
            Type::Float => Some(types::F32),
            Type::Double => Some(types::F64),
            other => return fail(helper, format!("the type {other:?} is not supported yet")),
        })
    }

    fn signature(&self, helper: &str, function_type: TypeId) -> Result<Signature, TranslateError> {
        let Type::Function {
            vararg,
            result,
            parameters,
        } = self.module.type_of(function_type)
        else {
            return fail(helper, "its type is not a function type");
        };
        if *vararg {
            return fail(helper, "it is variadic");
        }
        let mut signature = Signature::new(self.isa.default_call_conv());
        for parameter in parameters {
            let Some(ty) = self.clif_type(helper, *parameter)? else {
                return fail(helper, "a parameter of type void");
            };
            signature.params.push(AbiParam::new(ty));
        }
        if let Some(ty) = self.clif_type(helper, *result)? {
            signature.returns.push(AbiParam::new(ty));
        }
        Ok(signature)
    }

    /// Declares function `index` (once) and queues its body when the module defines it. `export`
    /// marks a helper the caller asked for.
    fn require(&mut self, index: usize, export: bool) -> Result<FuncId, TranslateError> {
        if let Some(id) = self.ids.get(&index) {
            return Ok(*id);
        }
        let function = &self.module.functions[index];
        let signature = self.signature(&function.name, function.function_type)?;
        // A body this decoder could not read still makes it a definition: defining it reports why.
        let defined = !matches!(function.body, Ok(None));
        if export && !defined {
            return fail(&function.name, "the library only declares it");
        }
        let linkage = if defined {
            Linkage::Export
        } else {
            Linkage::Import
        };
        let symbol = self.symbols.get(&index).unwrap_or(&function.name).clone();
        let id = self
            .object
            .declare_function(&symbol, linkage, &signature)
            .map_err(|error| TranslateError {
                helper: function.name.clone(),
                reason: format!("declaration ({error})"),
            })?;
        self.ids.insert(index, id);
        if defined {
            self.queue.push(index);
        }
        Ok(id)
    }

    /// Defines `symbol` as a function that calls the one already defined for function `index`
    /// with its own arguments and returns what it returns.
    fn forward(&mut self, index: usize, symbol: &str) -> Result<(), TranslateError> {
        let function = &self.module.functions[index];
        let signature = self.signature(&function.name, function.function_type)?;
        let target = self.ids[&index];
        let id = self
            .object
            .declare_function(symbol, Linkage::Export, &signature)
            .map_err(|error| TranslateError {
                helper: function.name.clone(),
                reason: format!("declaration of `{symbol}` ({error})"),
            })?;
        let mut context = Context::new();
        context.func.signature = signature;
        let mut builder_context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let entry = builder.create_block();
            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            let arguments = builder.block_params(entry).to_vec();
            let reference = self.object.declare_func_in_func(target, builder.func);
            let call = builder.ins().call(reference, &arguments);
            let results = builder.inst_results(call).to_vec();
            builder.ins().return_(&results);
            builder.seal_all_blocks();
            builder.finalize(self.isa.frontend_config());
        }
        self.object
            .define_function(id, &mut context)
            .map_err(|error| TranslateError {
                helper: function.name.clone(),
                reason: format!("code generation of `{symbol}` ({error})"),
            })
    }

    fn define(&mut self, index: usize) -> Result<(), TranslateError> {
        let module = self.module;
        let function: &Function = &module.functions[index];
        let name = function.name.as_str();
        let body = match &function.body {
            Ok(Some(body)) => body,
            Ok(None) => return fail(name, "the library only declares it"),
            Err(reason) => return fail(name, reason.clone()),
        };
        let id = self.ids[&index];
        let signature = self.signature(name, function.function_type)?;
        let mut context = Context::new();
        context.func.signature = signature;
        let mut builder_context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let entry = builder.create_block();
            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            let mut lowering = Lowering {
                module,
                body,
                helper: name,
                pointer: self.isa.pointer_type(),
                builder: &mut builder,
                values: HashMap::new(),
            };
            let parameters = lowering.builder.block_params(entry).to_vec();
            for (id, value) in body.values.iter().enumerate() {
                if let ValueKind::Argument(position) = value.kind {
                    lowering.values.insert(id as ValueId, parameters[position]);
                }
            }
            for (id, value) in body.values.iter().enumerate() {
                let ValueKind::Constant(constant) = &value.kind else {
                    continue;
                };
                // A constant that is not a scalar stays unmaterialized; using one is the error.
                let Ok(ty) = value_type(module, lowering.pointer, name, value.ty) else {
                    continue;
                };
                let builder = &mut *lowering.builder;
                let materialized = match constant {
                    ConstantValue::Integer(number) if ty.is_int() => {
                        let number = if matches!(module.type_of(value.ty), Type::Integer(1)) {
                            number & 1
                        } else {
                            *number
                        };
                        builder.ins().iconst(ty, number)
                    }
                    ConstantValue::Null | ConstantValue::Undefined if ty.is_int() => {
                        builder.ins().iconst(ty, 0)
                    }
                    ConstantValue::Null | ConstantValue::Undefined if ty == types::F32 => {
                        builder.ins().f32const(0.0)
                    }
                    ConstantValue::Null | ConstantValue::Undefined if ty == types::F64 => {
                        builder.ins().f64const(0.0)
                    }
                    _ => continue,
                };
                lowering.values.insert(id as ValueId, materialized);
            }
            let mut terminated = false;
            for instruction in &body.instructions {
                match instruction {
                    Instruction::Call {
                        callee,
                        function_type,
                        arguments,
                        result,
                    } => {
                        if let ValueKind::Constant(ConstantValue::InlineAsm {
                            asm,
                            constraints,
                            function_type: asm_type,
                        }) = &body.values[*callee as usize].kind
                        {
                            if asm_type != function_type {
                                return fail(name, "it calls inline assembly of another type");
                            }
                            lowering.inline_asm(asm, constraints, arguments, *result)?;
                            continue;
                        }
                        let ValueKind::Function(target) = body.values[*callee as usize].kind else {
                            return fail(
                                name,
                                match body.values[*callee as usize].kind {
                                    // INLINEASM in each of the older encodings LLVM has written it in.
                                    ValueKind::Constant(ConstantValue::Unsupported(18 | 23 | 28)) => {
                                        "it contains inline assembly in an old encoding, which is not supported"
                                    }
                                    _ => "it calls through a pointer",
                                },
                            );
                        };
                        if module.functions[target].name.starts_with("llvm.") {
                            return fail(
                                name,
                                format!(
                                    "it calls the intrinsic `{}`, which is not supported yet",
                                    module.functions[target].name
                                ),
                            );
                        }
                        let callee_id = self.require(target, false)?;
                        let reference = self
                            .object
                            .declare_func_in_func(callee_id, lowering.builder.func);
                        if module.functions[target].function_type != *function_type {
                            return fail(name, "it calls a function with another type");
                        }
                        let operands = arguments
                            .iter()
                            .map(|argument| operand(name, &lowering.values, *argument))
                            .collect::<Result<Vec<_>, _>>()?;
                        let call = lowering.builder.ins().call(reference, &operands);
                        if let (Some(result), Some(value)) =
                            (result, lowering.builder.inst_results(call).first())
                        {
                            lowering.values.insert(*result, *value);
                        }
                    }
                    Instruction::Return(value) => {
                        match value {
                            Some(value) => {
                                let value = operand(name, &lowering.values, *value)?;
                                lowering.builder.ins().return_(&[value]);
                            }
                            None => {
                                lowering.builder.ins().return_(&[]);
                            }
                        }
                        terminated = true;
                    }
                    other => lowering.instruction(other)?,
                }
            }
            if !terminated {
                return fail(name, "its body does not end in a return");
            }
            drop(lowering);
            builder.seal_all_blocks();
            builder.finalize(self.isa.frontend_config());
        }
        self.object
            .define_function(id, &mut context)
            .map_err(|error| TranslateError {
                helper: name.to_string(),
                reason: format!("code generation ({error})"),
            })?;
        Ok(())
    }
}

fn operand(
    helper: &str,
    values: &HashMap<ValueId, cranelift_codegen::ir::Value>,
    id: ValueId,
) -> Result<cranelift_codegen::ir::Value, TranslateError> {
    match values.get(&id) {
        Some(value) => Ok(*value),
        None => fail(
            helper,
            "it uses a global or a constant that is not a number, which is not supported yet",
        ),
    }
}
