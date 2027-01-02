//! The lowering of a C call that passes or returns a struct by value.
//!
//! The common preparation built the stdlib calls that move a `CValue` to and from scratch memory
//! ([`krusty::ir::IrCheckedOperation::ForeignStructCall`]). This only allocates that memory and
//! moves its bytes to and from the registers the System V x86-64 convention names for the
//! struct's eightbytes, so no Kotlin semantics are decided here.

use cranelift_codegen::ir::{AbiParam, MemFlagsData, StackSlotData, StackSlotKind};

use super::*;
use crate::codegen::struct_abi::{classify_struct, EightbyteClass, StructPassing, StructScalar};

fn register_type(class: EightbyteClass) -> types::Type {
    match class {
        EightbyteClass::Integer => types::I64,
        EightbyteClass::Sse => types::F64,
    }
}

impl BodyLowering<'_, '_, '_> {
    pub(in super::super) fn foreign_struct_call(
        &mut self,
        operation: &krusty::ir::IrCheckedOperation,
    ) -> Result<Option<Value>, Unsupported> {
        let krusty::ir::IrCheckedOperation::ForeignStructCall {
            target,
            pointer,
            arguments,
            parameters,
            result,
            slot,
            result_slot,
            argument_writes,
            result_read,
        } = operation
        else {
            return Err("a checked operation that is not a C struct call".into());
        };
        // The C function: a symbol the call names, or the address its pointer holds.
        let symbol = match pointer {
            Some(_) => None,
            None => Some(
                self.file
                    .callables
                    .callable(*target)
                    .and_then(|fact| fact.direct_c_function.as_ref())
                    .ok_or_else(|| {
                        Unsupported::from("a C struct call without its direct C function")
                    })?
                    .symbol()
                    .to_owned(),
            ),
        };
        // The scratch memory is as large as the largest struct the call moves.
        let mut scratch = 0u32;
        let mut layouts = Vec::with_capacity(parameters.len());
        for parameter in parameters.iter().chain([result]) {
            let layout = match parameter
                .non_null()
                .nominal_classifier()
                .filter(|class| class.matches("kotlinx/cinterop/CValue"))
                .and_then(|_| parameter.non_null().type_args().first().copied())
                .and_then(|class| class.non_null().nominal_classifier())
            {
                Some(class) => Some(self.file.classifiers.c_struct_layout(class).ok_or_else(
                    || declined!("`{}` has no C struct layout here", class.render()),
                )?),
                None => None,
            };
            if let Some(layout) = &layout {
                scratch = scratch.max(layout.size.next_multiple_of(8));
            }
            layouts.push(layout);
        }
        let result_layout = layouts.pop().flatten();
        let slot_data = StackSlotData::new(StackSlotKind::ExplicitSlot, scratch.max(8), 4);
        let stack_slot = self.builder.create_sized_stack_slot(slot_data);
        let address = self.builder.ins().stack_addr(types::I64, stack_slot, 0);
        let slot_type = argument_writes
            .iter()
            .flatten()
            .find_map(|write| match self.file.ir.expr(*write) {
                krusty::ir::IrExpr::Call { args, .. } => args
                    .first()
                    .and_then(|location| self.checked_type(*location)),
                _ => None,
            })
            .unwrap_or(Ty::Long);
        let variable = self.declare_value(*slot, slot_type)?;
        self.builder.def_var(variable, address);
        if let Some(result_slot) = result_slot {
            // The result is read through the struct class, whose instance is this same address.
            let struct_type = result
                .non_null()
                .type_args()
                .first()
                .copied()
                .ok_or_else(|| Unsupported::from("a C struct result without its struct class"))?;
            let variable = self.declare_value(*result_slot, struct_type)?;
            self.builder.def_var(variable, address);
        }

        // The receiver of a call through a pointer is evaluated before its arguments.
        let function_address = match pointer {
            Some(pointer) => {
                let Some(pointer_type) = self.checked_type(*pointer) else {
                    return Err("a C call through a pointer of an unknown type".into());
                };
                let Some(address) = self.coerce(*pointer, pointer_type)? else {
                    return Err("a function pointer of `Unit`".into());
                };
                if self.terminated {
                    return Ok(None);
                }
                Some(address)
            }
            None => None,
        };

        // Evaluate the operands in order, writing each struct to the scratch memory and loading
        // its eightbytes at once, before the next operand can reuse the memory.
        let mut carried: Vec<Ty> = Vec::new();
        let mut values: Vec<Value> = Vec::new();
        let mut memory_arguments: Vec<(usize, u32)> = Vec::new();
        for (index, argument) in arguments.iter().enumerate() {
            match (&layouts[index], argument_writes[index]) {
                (Some(layout), Some(write)) => {
                    let passing = classify_struct(layout.size, &scalars_of(layout));
                    let StructPassing::Registers(classes) = passing else {
                        // The caller's stack holds a copy of the struct: it has its own scratch
                        // memory, and the signature has the call copy `size` bytes from it.
                        let data = StackSlotData::new(
                            StackSlotKind::ExplicitSlot,
                            layout.size.next_multiple_of(8),
                            4,
                        );
                        let copy = self.builder.create_sized_stack_slot(data);
                        let copy_address = self.builder.ins().stack_addr(types::I64, copy, 0);
                        self.builder.def_var(variable, copy_address);
                        self.statement(write)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        memory_arguments.push((values.len(), layout.size));
                        carried.push(Ty::Long);
                        values.push(copy_address);
                        continue;
                    };
                    self.builder.def_var(variable, address);
                    self.statement(write)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    for (eightbyte, class) in classes.iter().enumerate() {
                        let value = self.builder.ins().load(
                            register_type(*class),
                            MemFlagsData::new(),
                            address,
                            (eightbyte * 8) as i32,
                        );
                        carried.push(match class {
                            EightbyteClass::Integer => Ty::Long,
                            EightbyteClass::Sse => Ty::Double,
                        });
                        values.push(value);
                    }
                }
                _ => {
                    let ty = parameters[index];
                    let Some(value) = self.coerce(*argument, ty)? else {
                        return Err("a `Unit` argument".into());
                    };
                    if self.terminated {
                        return Ok(None);
                    }
                    carried.push(ty);
                    values.push(value);
                }
            }
        }

        // How the result comes back: registers named by the classes, or through a hidden pointer.
        let mut result_classes: Vec<EightbyteClass> = Vec::new();
        let mut returned = *result;
        if let Some(layout) = &result_layout {
            match classify_struct(layout.size, &scalars_of(layout)) {
                StructPassing::Registers(classes) => {
                    returned = match classes[0] {
                        EightbyteClass::Integer => Ty::Long,
                        EightbyteClass::Sse => Ty::Double,
                    };
                    result_classes = classes;
                }
                StructPassing::Memory => {
                    returned = Ty::Unit;
                    carried.insert(0, Ty::Long);
                    values.insert(0, address);
                    for (position, _) in &mut memory_arguments {
                        *position += 1;
                    }
                }
            }
        }
        let mut signature = self.file.signature_of(&carried, returned)?;
        for (position, size) in &memory_arguments {
            signature.params[*position] = AbiParam::special(
                types::I64,
                cranelift_codegen::ir::ArgumentPurpose::StructArgument(*size),
            );
        }
        if let Some(second) = result_classes.get(1) {
            signature
                .returns
                .push(AbiParam::new(register_type(*second)));
        }
        let mut registers: Vec<Value> = Vec::new();
        match (&symbol, function_address) {
            (Some(symbol), _) => {
                let id = self.file.import_signature(symbol, signature)?;
                let waits = !self.file.non_blocking_c_functions.contains(symbol.as_str());
                self.foreign_call(waits, &mut |body| {
                    let func_ref = body.func_ref(id);
                    let call = body.builder.ins().call(func_ref, &values);
                    registers = body.builder.inst_results(call).to_vec();
                    Ok(call)
                })?;
            }
            (None, Some(address)) => {
                self.foreign_call(true, &mut |body| {
                    let signature = body.builder.import_signature(signature.clone());
                    let call = body
                        .builder
                        .ins()
                        .call_indirect(signature, address, &values);
                    registers = body.builder.inst_results(call).to_vec();
                    Ok(call)
                })?;
            }
            (None, None) => return Err("a C struct call without a function".into()),
        }
        match result_read {
            Some(read) => {
                for (eightbyte, value) in registers.iter().enumerate() {
                    self.builder.ins().store(
                        MemFlagsData::new(),
                        *value,
                        address,
                        (eightbyte * 8) as i32,
                    );
                }
                self.coerce(*read, *result)
            }
            // A scalar result, or none, comes back as the C function returns it.
            None => Ok(registers.first().copied()),
        }
    }
}

fn scalars_of(layout: &krusty::backend::CStructValueLayout) -> Vec<StructScalar> {
    layout
        .scalars
        .iter()
        .map(|scalar| StructScalar {
            offset: scalar.offset,
            size: scalar.size,
            float: scalar.float,
        })
        .collect()
}
