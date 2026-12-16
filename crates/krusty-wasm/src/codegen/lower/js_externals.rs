//! Emit the host adapters for checked JavaScript external declarations.

use krusty::ir::{IrFunction, IrJsExternal, IrJsExternalOperation, IrJsExternalType};
use krusty::types::{Ty, TyKind};

use super::{carrier, Code, Function, Module, Runtime, Unsupported, ValType, REFERENCE};
use crate::js_code::{CallbackValue, Closure, Crossing, JsFunction, JsResult, JsSource};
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
            IrJsExternalType::Function { nullable } => {
                params.push(REFERENCE);
                crossings.push(Crossing::Closure(closure(module, runtime, ty, nullable)?));
                code.local_get(index as u32);
            }
            IrJsExternalType::Kotlin(ty) => {
                params.push(carried.ok_or("a Unit parameter of a JavaScript external")?);
                crossings.push(if ty.non_null() == Ty::String {
                    Crossing::String
                } else if ty == Ty::Boolean {
                    Crossing::Boolean
                } else {
                    Crossing::Number
                });
                code.local_get(index as u32);
            }
        }
    }
    let result_type = crossing_type(function.ret, external.result)?;
    let result = match external.result {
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
    let ty = module.func_type(params, result_type.into_iter().collect());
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
    // JavaScript returns a Wasm i32 here. Fit it to the declared signed Kotlin result before
    // callers consume the carrier as a Byte or Short.
    if let IrJsExternalType::Kotlin(ty @ (Ty::Byte | Ty::Short)) = external.result {
        crate::numeric_conversions::fit(&mut code, Ty::Int, ty);
    }
    module.define(
        index,
        Function {
            ty: signature,
            locals: Vec::new(),
            code,
        },
    );
    Ok(())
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
) -> Result<Closure, Unsupported> {
    let TyKind::Fun(signature) = ty.non_null().kind() else {
        return Err("a JavaScript external function operand that is not a function type".into());
    };
    let parameters = signature
        .params
        .iter()
        .map(|&parameter| callback_value(parameter))
        .collect::<Result<Vec<_>, _>>()?;
    let result = callback_value(signature.ret)?;
    let export = runtime
        .js_functions
        .closure_export(&signature.params, signature.ret);
    let export = match export {
        Ok(existing) => existing,
        Err(name) => {
            define_closure_export(module, runtime, &name, &signature.params, signature.ret)?;
            name
        }
    };
    Ok(Closure {
        export,
        nullable,
        parameters,
        result,
    })
}

fn callback_value(ty: Ty) -> Result<CallbackValue, Unsupported> {
    Ok(match ty {
        Ty::Unit => CallbackValue::Unit,
        Ty::Boolean => CallbackValue::Boolean,
        Ty::Byte | Ty::Short | Ty::Int | Ty::Float | Ty::Double => CallbackValue::Number,
        _ if ty.non_null() == Ty::String => CallbackValue::String {
            nullable: ty.is_nullable(),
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
) -> Result<(), Unsupported> {
    let shape = runtime.function_shape(module, params.len());
    let mut types = vec![REFERENCE];
    for &parameter in params {
        types.push(carrier(parameter)?.ok_or("a Unit parameter of a JavaScript callback")?);
    }
    let mut locals = Vec::new();
    let mut code = Code::default();
    code.local_get(0);
    for (index, (&parameter, &carried)) in params.iter().zip(&types[1..]).enumerate() {
        code.local_get(index as u32 + 1);
        if carried != REFERENCE && !matches!(carried, ValType::Ref { .. }) {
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
    match result {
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
    let ty = module.func_type(types, result.into_iter().collect());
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
        IrJsExternalType::Function { nullable }
            if carried == Some(REFERENCE)
                && nullable == ty.is_nullable()
                && matches!(ty.non_null().kind(), TyKind::Fun(_)) =>
        {
            Ok(carried)
        }
        IrJsExternalType::Kotlin(declared)
            if ty == declared
                && (ty.non_null() == Ty::String
                    || matches!(
                        ty,
                        Ty::Unit
                            | Ty::Boolean
                            | Ty::Byte
                            | Ty::Short
                            | Ty::Int
                            | Ty::Float
                            | Ty::Double
                    )) =>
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
