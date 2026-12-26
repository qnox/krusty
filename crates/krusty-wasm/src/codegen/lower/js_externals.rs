//! Emit the host adapters for checked JavaScript external declarations.

use krusty::ir::{
    IrFunction, IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType,
};
use krusty::types::{Ty, TyKind};

use super::{carrier, Code, Function, Module, Runtime, Unsupported, ValType, REFERENCE};
use crate::encode::{BlockType, CompositeType, HeapType, SubType};
use crate::js_code::{
    CallbackValue, Closure, Crossing, FunctionShape, JsFunction, JsResult, JsSource,
    ResolvedCallback, ResolvedCrossing, Scalar,
};
use crate::js_external_reference::EXTERN_REF;
use crate::objects::immutable;
use crate::target::WasmTarget;

pub(super) fn define(
    module: &mut Module,
    runtime: &mut Runtime,
    index: u32,
    signature: u32,
    function: &IrFunction,
    external: &IrJsExternal,
) -> Result<(), Unsupported> {
    if runtime.wasm_target != WasmTarget::Js {
        return Err("a JavaScript external on a non-JavaScript Wasm target".into());
    }
    if function.body.is_some()
        || !function.is_static
        || function.dispatch_receiver.is_some()
        || function.params.len() != external.parameters.len()
    {
        return Err("a JavaScript external without a matching static declaration".into());
    }
    let source = source(&external.operation, &external.parameters)?;
    runtime.js_functions.declaring_package = external.package.clone();
    let mut call = ImportCall::default();
    for (index, (&ty, &crossing)) in function.params.iter().zip(&external.parameters).enumerate() {
        call.operand(
            module,
            runtime,
            ty,
            crossing,
            &external.callbacks,
            index as u32,
        )?;
    }
    let mut locals = Vec::new();
    let code = call.finish(
        module,
        runtime,
        source,
        ImportResult {
            ty: function.ret,
            crossing: external.result,
            callbacks: &external.callbacks,
        },
        function.params.len() as u32,
        &mut locals,
    )?;
    module.define(
        index,
        Function {
            ty: signature,
            locals,
            code,
        },
    );
    Ok(())
}

/// A call of a JavaScript import: the import's parameters and how each reaches JavaScript, and the
/// code that reads the operands from their locals.
#[derive(Default)]
pub(super) struct ImportCall {
    params: Vec<ValType>,
    crossings: Vec<Crossing>,
    code: Code,
}

/// The declared result of a JavaScript import and how it crosses.
pub(super) struct ImportResult<'a> {
    ty: Ty,
    crossing: IrJsExternalType,
    callbacks: &'a [IrJsExternalCallback],
}

impl ImportCall {
    /// Pass the operand of the declared type `ty` that `crossing` says how crosses, held in the
    /// local `slot` as its own carrier (a nullable scalar, a function value and a reference as
    /// the reference the Kotlin value is).
    pub(super) fn operand(
        &mut self,
        module: &mut Module,
        runtime: &mut Runtime,
        ty: Ty,
        crossing: IrJsExternalType,
        callbacks: &[IrJsExternalCallback],
        slot: u32,
    ) -> Result<(), Unsupported> {
        let carried = crossing_type(ty, crossing)?;
        match crossing {
            IrJsExternalType::Reference { nullable } => {
                self.params.push(EXTERN_REF);
                self.crossings.push(Crossing::Reference);
                runtime
                    .js_external_reference
                    .unwrap(module, &mut self.code, slot, nullable);
            }
            IrJsExternalType::Function { nullable, callback } => {
                self.params.push(REFERENCE);
                let callback = callbacks
                    .get(callback as usize)
                    .ok_or("a JavaScript external function operand without its callback")?;
                self.crossings.push(Crossing::Closure(closure(
                    module, runtime, ty, nullable, callback, callbacks,
                )?));
                self.code.local_get(slot);
            }
            IrJsExternalType::Kotlin(ty) if IrJsExternalType::is_nullable_scalar(ty) => {
                let value =
                    carrier(ty.non_null())?.ok_or("a nullable Unit of a JavaScript external")?;
                self.params.push(ValType::I32);
                self.params.push(value);
                self.crossings
                    .push(Crossing::Nullable(scalar(ty.non_null())));
                self.code.local_get(slot).ref_is_null();
                unbox_or_zero(module, runtime, &mut self.code, ty.non_null(), value, slot)?;
            }
            IrJsExternalType::Kotlin(ty) => {
                self.params
                    .push(carried.ok_or("a Unit parameter of a JavaScript external")?);
                self.crossings.push(match ty {
                    _ if ty.non_null() == Ty::String => Crossing::String,
                    Ty::Boolean => Crossing::Boolean,
                    Ty::UInt => Crossing::UnsignedInt,
                    Ty::ULong => Crossing::UnsignedLong,
                    _ => Crossing::Number,
                });
                self.code.local_get(slot);
            }
        }
        Ok(())
    }

    /// Call the import of `source` with the operands passed, and leave its result on the stack as
    /// the Kotlin value of the declared result: `locals` receives the scratch locals the code
    /// uses, numbered from `first_local`.
    pub(super) fn finish(
        self,
        module: &mut Module,
        runtime: &mut Runtime,
        source: JsSource,
        result: ImportResult,
        first_local: u32,
        locals: &mut Vec<ValType>,
    ) -> Result<Code, Unsupported> {
        let ImportResult {
            ty: ret,
            crossing: result_crossing,
            callbacks,
        } = result;
        let result_type = crossing_type(ret, result_crossing)?;
        let nullable_result = match result_crossing {
            IrJsExternalType::Kotlin(ty) if IrJsExternalType::is_nullable_scalar(ty) => Some((
                ty.non_null(),
                carrier(ty.non_null())?.ok_or("a nullable Unit result of a JavaScript external")?,
            )),
            _ => None,
        };
        let result = match result_crossing {
            IrJsExternalType::Kotlin(ty) if nullable_result.is_some() => {
                JsResult::Nullable(scalar(ty.non_null()))
            }
            IrJsExternalType::Kotlin(ty) if ty.non_null() == Ty::String => JsResult::String {
                nullable: ty.is_nullable(),
            },
            IrJsExternalType::Reference { nullable } => {
                runtime.js_external_reference.define_export(module);
                JsResult::Reference { nullable }
            }
            IrJsExternalType::Function { nullable, callback } => JsResult::JsFunction {
                adapter: function_value_export(
                    module,
                    runtime,
                    ret,
                    callbacks.get(callback as usize),
                    callbacks,
                )?,
                nullable,
            },
            _ => JsResult::Direct,
        };
        let import = module.declare();
        let import_results = match nullable_result {
            Some((_, value)) => vec![ValType::I32, value],
            None => result_type.into_iter().collect(),
        };
        let ty = module.func_type(self.params, import_results);
        runtime.js_functions.import_typed(
            module,
            (runtime.chars, runtime.string),
            import,
            ty,
            JsFunction {
                source,
                crossings: self.crossings,
                result,
            },
        );
        let mut code = self.code;
        code.call(import);
        if let Some((ty, value)) = nullable_result {
            // The import answers whether the result is `null`, then its value.
            let slot = first_local + locals.len() as u32;
            locals.push(value);
            code.local_set(slot).if_(BlockType::Value(REFERENCE));
            code.ref_null(HeapType::None).else_().local_get(slot);
            crate::numeric_conversions::fit(&mut code, Ty::Int, ty);
            let form = runtime
                .box_form(module, ty, value)?
                .ok_or("a nullable scalar result that has no box")?;
            let scratch = form.needs_scratch().then(|| {
                locals.push(value);
                first_local + locals.len() as u32 - 1
            });
            form.emit_box(&mut code, scratch);
            code.end();
        }
        // JavaScript returns a Wasm i32 here. Fit it to the declared signed Kotlin result before
        // callers consume the carrier as a Byte or Short.
        if let IrJsExternalType::Kotlin(
            ty @ (Ty::Byte | Ty::Short | Ty::Char | Ty::UByte | Ty::UShort),
        ) = result_crossing
        {
            crate::numeric_conversions::fit(&mut code, Ty::Int, ty);
        }
        Ok(code)
    }
}

fn scalar(ty: Ty) -> Scalar {
    match ty {
        Ty::Boolean => Scalar::Boolean,
        Ty::UInt => Scalar::UnsignedInt,
        Ty::ULong => Scalar::UnsignedLong,
        Ty::Long => Scalar::Wide,
        _ => Scalar::Number,
    }
}

/// With whether `index` is `null` on the stack, leave its unboxed value, or zero when it is `null`.
fn unbox_or_zero(
    module: &mut Module,
    runtime: &mut Runtime,
    code: &mut Code,
    ty: Ty,
    value: ValType,
    index: u32,
) -> Result<(), Unsupported> {
    let form = runtime
        .box_form(module, ty, value)?
        .ok_or("a nullable scalar that has no box")?;
    code.local_get(index)
        .ref_is_null()
        .if_(BlockType::Value(value));
    zero(code, value);
    code.else_().local_get(index);
    form.emit_unbox(code);
    code.end();
    Ok(())
}

fn zero(code: &mut Code, value: ValType) {
    match value {
        ValType::I64 => code.i64_const(0),
        ValType::F32 => code.f32_const(0.0),
        ValType::F64 => code.f64_const(0.0),
        _ => code.i32_const(0),
    };
}

/// The export that calls a Kotlin function value of the function type `ty`, and how the loader's
/// wrapper converts what crosses it. The export takes the function value and its arguments as
/// their own carriers, boxes the arguments as the function value's entry takes them, and unboxes
/// what the entry answers.
fn closure(
    module: &mut Module,
    runtime: &mut Runtime,
    ty: Ty,
    nullable: bool,
    callback: &IrJsExternalCallback,
    callbacks: &[IrJsExternalCallback],
) -> Result<Closure, Unsupported> {
    let TyKind::Fun(signature) = ty.non_null().kind() else {
        return Err("a JavaScript external function operand that is not a function type".into());
    };
    if signature.params.len() != callback.parameters.len() {
        return Err("a JavaScript external callback of a different arity".into());
    }
    let mut parameters = Vec::with_capacity(callback.parameters.len());
    for (&parameter, &crossing) in signature.params.iter().zip(&callback.parameters) {
        parameters.push(match crossing {
            // The host calls with a function: Kotlin gets a function value that calls it.
            IrJsExternalType::Function { nullable, callback } => CallbackValue::JsFunction {
                adapter: function_value_export(
                    module,
                    runtime,
                    parameter,
                    callbacks.get(callback as usize),
                    callbacks,
                )?,
                nullable,
            },
            _ => callback_value(parameter, crossing)?,
        });
    }
    let result = match callback.result {
        // Kotlin answers a function value: the host gets a function that calls it.
        IrJsExternalType::Function { nullable, callback } => {
            let nested = callbacks
                .get(callback as usize)
                .ok_or("a JavaScript callback function result without its callback")?;
            CallbackValue::KotlinFunction(Box::new(closure(
                module,
                runtime,
                signature.ret,
                nullable,
                nested,
                callbacks,
            )?))
        }
        crossing => callback_value(signature.ret, crossing)?,
    };
    let shape = (
        signature.params.to_vec(),
        signature.ret,
        resolve(callbacks, callback)?,
    );
    let export = match runtime.js_functions.closure_export(shape) {
        Ok(existing) => existing,
        Err(name) => {
            define_closure_export(
                module,
                runtime,
                &name,
                &signature.params,
                signature.ret,
                callback,
            )?;
            name
        }
    };
    if parameters
        .iter()
        .any(|value| matches!(value, CallbackValue::Reference { .. }))
    {
        runtime.js_external_reference.define_export(module);
    }
    Ok(Closure {
        export,
        nullable,
        parameters,
        result,
    })
}

fn resolve(
    callbacks: &[IrJsExternalCallback],
    callback: &IrJsExternalCallback,
) -> Result<ResolvedCallback, Unsupported> {
    let one = |crossing: IrJsExternalType| -> Result<ResolvedCrossing, Unsupported> {
        Ok(match crossing {
            IrJsExternalType::Kotlin(ty) => ResolvedCrossing::Kotlin(ty),
            IrJsExternalType::Reference { nullable } => ResolvedCrossing::Reference { nullable },
            IrJsExternalType::Function { nullable, callback } => ResolvedCrossing::Function {
                nullable,
                callback: Box::new(resolve(
                    callbacks,
                    callbacks
                        .get(callback as usize)
                        .ok_or("a JavaScript function component without its callback")?,
                )?),
            },
        })
    };
    Ok(ResolvedCallback {
        parameters: callback
            .parameters
            .iter()
            .map(|&crossing| one(crossing))
            .collect::<Result<_, _>>()?,
        result: one(callback.result)?,
    })
}

fn callback_value(ty: Ty, crossing: IrJsExternalType) -> Result<CallbackValue, Unsupported> {
    Ok(match crossing {
        IrJsExternalType::Reference { nullable } if nullable == ty.is_nullable() => {
            CallbackValue::Reference { nullable }
        }
        IrJsExternalType::Kotlin(declared) if declared == ty => match ty {
            Ty::Unit => CallbackValue::Unit,
            Ty::Boolean => CallbackValue::Boolean,
            Ty::UInt => CallbackValue::UnsignedInt,
            Ty::ULong => CallbackValue::UnsignedLong,
            _ if IrJsExternalType::is_nullable_scalar(ty) => {
                CallbackValue::Nullable(scalar(ty.non_null()))
            }
            _ if ty.non_null() == Ty::String => CallbackValue::String {
                nullable: ty.is_nullable(),
            },
            _ if IrJsExternalType::crosses_by_value(ty) => CallbackValue::Number,
            _ => return Err(format!("the type `{ty:?}` in a JavaScript callback")),
        },
        _ => return Err(format!("the type `{ty:?}` in a JavaScript callback")),
    })
}

/// The export that makes a Kotlin function value of the function type `ty` of a JavaScript
/// function. The value is an object holding the function; calling it enters an entry that passes
/// its arguments to the function the way an external's operands cross, calls it through the
/// loader and answers the result the way an external's result crosses.
fn function_value_export(
    module: &mut Module,
    runtime: &mut Runtime,
    ty: Ty,
    callback: Option<&IrJsExternalCallback>,
    callbacks: &[IrJsExternalCallback],
) -> Result<String, Unsupported> {
    let TyKind::Fun(signature) = ty.non_null().kind() else {
        return Err("a JavaScript function operand that is not a function type".into());
    };
    let callback = callback.ok_or("a JavaScript function component without its callback")?;
    if signature.params.len() != callback.parameters.len() {
        return Err("a JavaScript function component of a different arity".into());
    }
    let shape: FunctionShape = (
        signature.params.to_vec(),
        signature.ret,
        resolve(callbacks, callback)?,
    );
    let name = match runtime.js_functions.function_value_export(shape) {
        Ok(existing) => return Ok(existing),
        Err(name) => name,
    };
    let arity = signature.params.len();
    let function_shape = runtime.function_shape(module, arity);
    let objects = &runtime.objects;
    // The prefix every function value has, then the JavaScript function.
    let structure = module.subtype(SubType {
        composite: CompositeType::Struct(vec![
            immutable(ValType::reference(objects.any_table)),
            immutable(ValType::I32),
            immutable(EXTERN_REF),
        ]),
        supertype: Some(runtime.identity.object),
        open: false,
    });
    let entry = define_function_value_entry(
        module,
        runtime,
        (structure, function_shape.invoke),
        signature,
        callback,
        callbacks,
    )?;
    let objects = &mut runtime.objects;
    let (class, itable) = objects
        .interfaces
        .class(module, objects.itable, vec![structure]);
    objects.interfaces.function_instance_of(class, arity, false);
    objects
        .interfaces
        .implement(class, function_shape.protocol, entry)?;
    let equals = runtime.objects.identity_equals;
    let hash_code = runtime.identity.hash_code;
    let class_name = crate::function_value_names::js_closure_class_name(
        &runtime.js_functions.declaring_package,
        signature,
    )
    .ok_or("a function value of a JavaScript function whose type kotlinc-wasm names otherwise")?;
    let to_string = runtime.function_value_to_string(module, &class_name);
    let mut init = Code::default();
    for function in [equals, hash_code, to_string] {
        module.reference_function(function);
        init.ref_func(function);
    }
    module.reference_function(entry);
    init.global_get(itable);
    runtime.objects.push_type_info(&mut init, None);
    init.ref_func(entry).struct_new(function_shape.table);
    let table = module.constant_global(ValType::reference(function_shape.table), init);
    let make = module.declare();
    let ty = module.func_type(vec![EXTERN_REF], vec![REFERENCE]);
    let mut code = Code::default();
    code.global_get(table)
        .call(runtime.identity.allocate)
        .local_get(0)
        .struct_new(structure);
    module.define(
        make,
        Function {
            ty,
            locals: Vec::new(),
            code,
        },
    );
    module.export_function(&name, make);
    Ok(name)
}

/// The entry of a function value of a JavaScript function: `(this, arguments…) -> result`, every
/// operand a reference.
fn define_function_value_entry(
    module: &mut Module,
    runtime: &mut Runtime,
    (structure, entry_type): (u32, u32),
    signature: &krusty::types::FnSig,
    callback: &IrJsExternalCallback,
    callbacks: &[IrJsExternalCallback],
) -> Result<u32, Unsupported> {
    let (params, ret) = (&signature.params[..], signature.ret);
    let first_local = params.len() as u32 + 1;
    let mut locals = Vec::new();
    let mut call = ImportCall::default();
    let mut slots = Vec::with_capacity(params.len());
    // An argument that is not already a reference is unpacked into a local of its carrier.
    for (index, (&ty, &crossing)) in params.iter().zip(&callback.parameters).enumerate() {
        let argument = index as u32 + 1;
        let IrJsExternalType::Kotlin(declared) = crossing else {
            slots.push(argument);
            continue;
        };
        let carried = carrier(ty)?;
        if IrJsExternalType::is_nullable_scalar(declared) || carried == Some(REFERENCE) {
            slots.push(argument);
            continue;
        }
        let carried = carried.ok_or("a Unit parameter of a JavaScript function value")?;
        let slot = first_local + locals.len() as u32;
        locals.push(carried);
        call.code.local_get(argument);
        match carried {
            ValType::Ref { heap, .. } => {
                call.code.ref_cast(true, heap);
            }
            _ => {
                runtime
                    .box_form(module, ty, carried)?
                    .ok_or("a function value argument that has no box")?
                    .emit_unbox(&mut call.code);
            }
        }
        call.code.local_set(slot);
        slots.push(slot);
    }
    // The JavaScript function the value holds comes first.
    call.params.push(EXTERN_REF);
    call.crossings.push(Crossing::Reference);
    call.code
        .local_get(0)
        .ref_cast(false, HeapType::Concrete(structure))
        .struct_get(structure, 2);
    for ((&ty, &crossing), slot) in params.iter().zip(&callback.parameters).zip(slots) {
        call.operand(module, runtime, ty, crossing, callbacks, slot)?;
    }
    let mut code = call.finish(
        module,
        runtime,
        JsSource::Inline("(callee, ...args) => callee(...args)".to_owned()),
        ImportResult {
            ty: ret,
            crossing: callback.result,
            callbacks,
        },
        first_local,
        &mut locals,
    )?;
    // The result becomes the reference every function value answers.
    match (carrier(ret)?, callback.result) {
        (None, _) => {
            let unit = runtime.unit_object(module);
            code.global_get(unit);
        }
        (Some(carried), IrJsExternalType::Kotlin(declared))
            if !IrJsExternalType::is_nullable_scalar(declared)
                && !matches!(carried, ValType::Ref { .. }) =>
        {
            let form = runtime
                .box_form(module, ret, carried)?
                .ok_or("a function value result that has no box")?;
            let scratch = form.needs_scratch().then(|| {
                locals.push(carried);
                first_local + locals.len() as u32 - 1
            });
            form.emit_box(&mut code, scratch);
        }
        _ => {}
    }
    let entry = module.declare();
    module.define(
        entry,
        Function {
            ty: entry_type,
            locals,
            code,
        },
    );
    Ok(entry)
}

fn define_closure_export(
    module: &mut Module,
    runtime: &mut Runtime,
    name: &str,
    params: &[Ty],
    ret: Ty,
    callback: &IrJsExternalCallback,
) -> Result<(), Unsupported> {
    let shape = runtime.function_shape(module, params.len());
    // A nullable scalar is passed as whether it is `null`, then its value. A reference is
    // passed as the module's opaque host value, which the function value takes as it is.
    let mut types = vec![REFERENCE];
    let mut slots = Vec::new();
    for &parameter in params {
        slots.push(types.len() as u32);
        if IrJsExternalType::is_nullable_scalar(parameter) {
            types.push(ValType::I32);
            types.push(carrier(parameter.non_null())?.ok_or("a nullable Unit callback parameter")?);
        } else {
            types.push(carrier(parameter)?.ok_or("a Unit parameter of a JavaScript callback")?);
        }
    }
    let mut locals = Vec::new();
    let mut code = Code::default();
    code.local_get(0);
    for ((&parameter, &slot), &crossing) in params.iter().zip(&slots).zip(&callback.parameters) {
        if IrJsExternalType::is_nullable_scalar(parameter) {
            let value = types[slot as usize + 1];
            let ty = parameter.non_null();
            let form = runtime
                .box_form(module, ty, value)?
                .ok_or("a callback parameter that has no box")?;
            code.local_get(slot).if_(BlockType::Value(REFERENCE));
            code.ref_null(HeapType::None).else_().local_get(slot + 1);
            crate::numeric_conversions::fit(&mut code, Ty::Int, ty);
            let scratch = form.needs_scratch().then(|| {
                locals.push(value);
                (types.len() + locals.len() - 1) as u32
            });
            form.emit_box(&mut code, scratch);
            code.end();
            continue;
        }
        let carried = types[slot as usize];
        code.local_get(slot);
        let is_reference = matches!(crossing, IrJsExternalType::Reference { .. });
        if !is_reference && carried != REFERENCE && !matches!(carried, ValType::Ref { .. }) {
            // JavaScript passes an unrestricted number: fit it to the declared width first, as an
            // external's own result is.
            crate::numeric_conversions::fit(&mut code, Ty::Int, parameter);
            let form = runtime
                .box_form(module, parameter, carried)?
                .ok_or("a callback parameter that has no box")?;
            let scratch = form.needs_scratch().then(|| {
                locals.push(carried);
                (types.len() + locals.len() - 1) as u32
            });
            form.emit_box(&mut code, scratch);
        }
    }
    let stub = runtime.objects.interfaces.stub(module, shape.protocol);
    code.call(stub);
    let result = carrier(ret)?;
    let mut results = result.into_iter().collect::<Vec<_>>();
    match result {
        _ if IrJsExternalType::is_nullable_scalar(ret) => {
            // The entry answers a box or `null`: answer whether it is `null`, then its value.
            let value = carrier(ret.non_null())?.ok_or("a nullable Unit callback result")?;
            let slot = (types.len() + locals.len()) as u32;
            locals.push(REFERENCE);
            code.local_set(slot).local_get(slot).ref_is_null();
            unbox_or_zero(module, runtime, &mut code, ret.non_null(), value, slot)?;
            results = vec![ValType::I32, value];
        }
        _ if matches!(callback.result, IrJsExternalType::Reference { .. }) => {
            // The entry answers the module's opaque host value: answer the host's own.
            let IrJsExternalType::Reference { nullable } = callback.result else {
                unreachable!()
            };
            let slot = (types.len() + locals.len()) as u32;
            locals.push(REFERENCE);
            code.local_set(slot);
            runtime
                .js_external_reference
                .unwrap(module, &mut code, slot, nullable);
            results = vec![EXTERN_REF];
        }
        None => {
            code.drop_();
        }
        Some(value) if matches!(value, ValType::Ref { .. }) => {
            if value != REFERENCE {
                let ValType::Ref { heap, .. } = value else {
                    unreachable!()
                };
                code.ref_cast(true, heap);
            }
        }
        Some(value) => {
            runtime
                .box_form(module, ret, value)?
                .ok_or("a callback result that has no box")?
                .emit_unbox(&mut code);
        }
    }
    let index = module.declare();
    let ty = module.func_type(types, results);
    module.define(index, Function { ty, locals, code });
    module.export_function(name, index);
    Ok(())
}

fn crossing_type(ty: Ty, crossing: IrJsExternalType) -> Result<Option<ValType>, Unsupported> {
    let carried = carrier(ty)?;
    match crossing {
        IrJsExternalType::Reference { nullable }
            if carried == Some(REFERENCE) && nullable == ty.is_nullable() =>
        {
            Ok(carried)
        }
        IrJsExternalType::Function { nullable, .. }
            if carried == Some(REFERENCE)
                && nullable == ty.is_nullable()
                && matches!(ty.non_null().kind(), TyKind::Fun(_)) =>
        {
            Ok(carried)
        }
        IrJsExternalType::Kotlin(declared)
            if ty == declared && IrJsExternalType::crosses_by_value(ty) =>
        {
            Ok(carried)
        }
        _ => Err(format!("the type `{ty:?}` in a JavaScript external")),
    }
}

fn source(
    operation: &IrJsExternalOperation,
    parameters: &[IrJsExternalType],
) -> Result<JsSource, Unsupported> {
    match operation {
        IrJsExternalOperation::GlobalGet { name } if parameters.is_empty() => {
            if !global_binding(name) {
                return Err(format!("the global JavaScript binding `{name}`"));
            }
            Ok(JsSource::GlobalBinding(name.clone()))
        }
        IrJsExternalOperation::GlobalCall { name } => {
            if !global_binding(name) {
                return Err(format!("the global JavaScript binding `{name}`"));
            }
            Ok(JsSource::GlobalCall(name.clone()))
        }
        IrJsExternalOperation::Construct { name } => {
            if !global_binding(name) {
                return Err(format!("the global JavaScript binding `{name}`"));
            }
            Ok(JsSource::Inline(format!(
                "(...args) => new {name}(...args)"
            )))
        }
        IrJsExternalOperation::Method { name }
            if matches!(
                parameters.first(),
                Some(IrJsExternalType::Reference { nullable: false })
            ) =>
        {
            let name = name.escape_default();
            Ok(JsSource::Inline(format!(
                "(receiver, ...args) => receiver[\"{name}\"](...args)"
            )))
        }
        IrJsExternalOperation::Code {
            parameters: names,
            code,
            returns,
        } if names.len() == parameters.len() => Ok(JsSource::Inline(
            super::super::super::js_code::arrow_function(names, code, *returns),
        )),
        _ => Err("a JavaScript external with invalid operation operands".into()),
    }
}

/// A checked global name must be an IdentifierReference in an ECMAScript module. A property
/// access takes an ordinary quoted string and does not have this lexical requirement.
fn global_binding(name: &str) -> bool {
    let start = |ch: u8| ch.is_ascii_alphabetic() || matches!(ch, b'_' | b'$');
    let mut chars = name.bytes();
    chars.next().is_some_and(start)
        && chars.all(|ch| start(ch) || ch.is_ascii_digit())
        && !matches!(
            name,
            "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "let"
                | "new"
                | "null"
                | "package"
                | "private"
                | "protected"
                | "public"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typeof"
                | "var"
                | "void"
                | "while"
                | "with"
                | "yield"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_method_calls_the_escaped_property_on_the_host_receiver() {
        let method = IrJsExternalOperation::Method {
            name: "quotes\"\\\né".into(),
        };
        let Ok(JsSource::Inline(method_code)) =
            source(&method, &[IrJsExternalType::Reference { nullable: false }])
        else {
            panic!("the external must read the quoted receiver property");
        };
        assert_eq!(
            method_code,
            r#"(receiver, ...args) => receiver["quotes\"\\\n\u{e9}"](...args)"#
        );
        assert_eq!(
            source(&method, &[IrJsExternalType::Reference { nullable: true }]).err(),
            Some("a JavaScript external with invalid operation operands".to_string()),
        );
    }

    #[test]
    fn a_construction_creates_an_instance_of_the_global_class() {
        let construct = IrJsExternalOperation::Construct {
            name: "WeakRef".into(),
        };
        let Ok(JsSource::Inline(code)) = source(
            &construct,
            &[IrJsExternalType::Reference { nullable: false }],
        ) else {
            panic!("the external must construct the global class");
        };
        assert_eq!(code, "(...args) => new WeakRef(...args)");
        assert_eq!(
            source(
                &IrJsExternalOperation::Construct { name: "x.y".into() },
                &[],
            )
            .err(),
            Some("the global JavaScript binding `x.y`".to_string()),
        );
    }

    #[test]
    fn a_global_requires_a_module_identifier() {
        for name in ["this", "await", "interface", "x.y", "first value"] {
            assert_eq!(
                source(&IrJsExternalOperation::GlobalGet { name: name.into() }, &[]).err(),
                Some(format!("the global JavaScript binding `{name}`")),
            );
        }
        assert!(matches!(
            source(&IrJsExternalOperation::GlobalGet { name: "$host0".into() }, &[]),
            Ok(JsSource::GlobalBinding(name)) if name == "$host0"
        ));
    }
}
