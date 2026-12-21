//! Emit the host adapters for checked JavaScript external declarations.

use krusty::ir::{
    IrFunction, IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType,
};
use krusty::types::{Ty, TyKind};

use super::{carrier, Code, Function, Module, Runtime, Unsupported, ValType, REFERENCE};
use crate::encode::{BlockType, HeapType};
use crate::js_code::{CallbackValue, Closure, Crossing, JsFunction, JsResult, JsSource, Scalar};
use crate::js_external_reference::EXTERN_REF;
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
    let mut params = Vec::new();
    let mut crossings = Vec::new();
    let mut code = Code::default();
    for (index, (&ty, &crossing)) in function.params.iter().zip(&external.parameters).enumerate() {
        let carried = crossing_type(ty, crossing)?;
        match crossing {
            IrJsExternalType::Reference { nullable } => {
                params.push(EXTERN_REF);
                crossings.push(Crossing::Reference);
                runtime
                    .js_external_reference
                    .unwrap(module, &mut code, index as u32, nullable);
            }
            IrJsExternalType::Function { nullable, callback } => {
                params.push(REFERENCE);
                let callback = external
                    .callbacks
                    .get(callback as usize)
                    .ok_or("a JavaScript external function operand without its callback")?;
                crossings.push(Crossing::Closure(closure(
                    module, runtime, ty, nullable, callback,
                )?));
                code.local_get(index as u32);
            }
            IrJsExternalType::Kotlin(ty) if IrJsExternalType::is_nullable_scalar(ty) => {
                let value =
                    carrier(ty.non_null())?.ok_or("a nullable Unit of a JavaScript external")?;
                params.push(ValType::I32);
                params.push(value);
                crossings.push(Crossing::Nullable(scalar(ty.non_null())));
                code.local_get(index as u32).ref_is_null();
                unbox_or_zero(
                    module,
                    runtime,
                    &mut code,
                    ty.non_null(),
                    value,
                    index as u32,
                )?;
            }
            IrJsExternalType::Kotlin(ty) => {
                params.push(carried.ok_or("a Unit parameter of a JavaScript external")?);
                crossings.push(match ty {
                    _ if ty.non_null() == Ty::String => Crossing::String,
                    Ty::Boolean => Crossing::Boolean,
                    Ty::UInt => Crossing::UnsignedInt,
                    Ty::ULong => Crossing::UnsignedLong,
                    _ => Crossing::Number,
                });
                code.local_get(index as u32);
            }
        }
    }
    let result_type = crossing_type(function.ret, external.result)?;
    let nullable_result = match external.result {
        IrJsExternalType::Kotlin(ty) if IrJsExternalType::is_nullable_scalar(ty) => Some((
            ty.non_null(),
            carrier(ty.non_null())?.ok_or("a nullable Unit result of a JavaScript external")?,
        )),
        _ => None,
    };
    let result = match external.result {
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
        _ => JsResult::Direct,
    };
    let import = module.declare();
    let import_results = match nullable_result {
        Some((_, value)) => vec![ValType::I32, value],
        None => result_type.into_iter().collect(),
    };
    let ty = module.func_type(params, import_results);
    runtime.js_functions.import_typed(
        module,
        (runtime.chars, runtime.string),
        import,
        ty,
        JsFunction {
            source,
            crossings,
            result,
        },
    );
    code.call(import);
    let mut locals = Vec::new();
    if let Some((ty, value)) = nullable_result {
        // The import answers whether the result is `null`, then its value.
        let slot = function.params.len() as u32;
        locals.push(value);
        code.local_set(slot).if_(BlockType::Value(REFERENCE));
        code.ref_null(HeapType::None).else_().local_get(slot);
        crate::numeric_conversions::fit(&mut code, Ty::Int, ty);
        let form = runtime
            .box_form(module, ty, value)?
            .ok_or("a nullable scalar result that has no box")?;
        let scratch = form.needs_scratch().then(|| {
            locals.push(value);
            slot + locals.len() as u32 - 1
        });
        form.emit_box(&mut code, scratch);
        code.end();
    }
    // JavaScript returns a Wasm i32 here. Fit it to the declared signed Kotlin result before
    // callers consume the carrier as a Byte or Short.
    if let IrJsExternalType::Kotlin(
        ty @ (Ty::Byte | Ty::Short | Ty::Char | Ty::UByte | Ty::UShort),
    ) = external.result
    {
        crate::numeric_conversions::fit(&mut code, Ty::Int, ty);
    }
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
) -> Result<Closure, Unsupported> {
    let TyKind::Fun(signature) = ty.non_null().kind() else {
        return Err("a JavaScript external function operand that is not a function type".into());
    };
    if signature.params.len() != callback.parameters.len() {
        return Err("a JavaScript external callback of a different arity".into());
    }
    let parameters = signature
        .params
        .iter()
        .zip(&callback.parameters)
        .map(|(&parameter, &crossing)| callback_value(parameter, crossing))
        .collect::<Result<Vec<_>, _>>()?;
    let result = callback_value(signature.ret, callback.result)?;
    let export = match runtime.js_functions.closure_export(callback) {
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
