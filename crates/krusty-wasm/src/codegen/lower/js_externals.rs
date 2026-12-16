//! Emit the host adapters for checked JavaScript external declarations.

use krusty::ir::{IrFunction, IrJsExternal, IrJsExternalOperation, IrJsExternalType};
use krusty::types::Ty;

use super::{carrier, Code, Function, Module, Runtime, Unsupported, ValType, REFERENCE};
use crate::js_code::{Crossing, JsFunction, JsResult, JsSource};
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
            IrJsExternalType::Callback(_) => {
                runtime.export_unit_callback(module);
                params.push(REFERENCE);
                crossings.push(Crossing::UnitCallback);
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
        IrJsExternalType::Callback(_) => {
            return Err("a JavaScript external returning a Kotlin callback".into());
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

fn crossing_type(ty: Ty, crossing: IrJsExternalType) -> Result<Option<ValType>, Unsupported> {
    let carried = carrier(ty)?;
    match crossing {
        IrJsExternalType::Reference { nullable }
            if carried == Some(REFERENCE) && nullable == ty.is_nullable() =>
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
        IrJsExternalType::Callback(declared)
            if ty == declared
                && ty == Ty::fun(Vec::new(), Ty::Unit)
                && carried == Some(REFERENCE) =>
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
