//! Emit the host adapters for checked JavaScript external declarations.

use krusty::ir::{IrFunction, IrJsExternal, IrJsExternalOperation, IrJsExternalType};
use krusty::types::Ty;

use super::{Code, Function, Module, REFERENCE, Runtime, Unsupported, ValType, carrier};
use crate::js_code::{Crossing, JsFunction, JsResult};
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
            code: source,
            crossings,
            result,
        },
    );
    code.call(import);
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
        _ => Err(format!("the type `{ty:?}` in a JavaScript external")),
    }
}

fn source(
    operation: &IrJsExternalOperation,
    parameters: &[IrJsExternalType],
) -> Result<String, Unsupported> {
    match operation {
        IrJsExternalOperation::GlobalGet { name } if parameters.is_empty() => {
            let mut chars = name.bytes();
            let start = |ch: u8| ch.is_ascii_alphabetic() || matches!(ch, b'_' | b'$');
            if !chars.next().is_some_and(start) || !chars.all(|ch| start(ch) || ch.is_ascii_digit())
            {
                return Err(format!("the global JavaScript binding `{name}`"));
            }
            Ok(format!("() => {name}"))
        }
        IrJsExternalOperation::Method { name }
            if matches!(
                parameters.first(),
                Some(IrJsExternalType::Reference { nullable: false })
            ) =>
        {
            let name = name.escape_default();
            Ok(format!(
                "(receiver, ...args) => receiver[\"{name}\"](...args)"
            ))
        }
        _ => Err("a JavaScript external with invalid operation operands".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_method_calls_the_escaped_property_on_the_host_receiver() {
        let method = IrJsExternalOperation::Method {
            name: "quotes\"\\\né".into(),
        };
        assert_eq!(
            source(&method, &[IrJsExternalType::Reference { nullable: false }]),
            Ok(r#"(receiver, ...args) => receiver["quotes\"\\\n\u{e9}"](...args)"#.to_string()),
        );
        assert_eq!(
            source(&method, &[IrJsExternalType::Reference { nullable: true }]),
            Err("a JavaScript external with invalid operation operands".to_string()),
        );
    }
}
