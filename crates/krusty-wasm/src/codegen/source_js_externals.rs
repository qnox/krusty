//! Realize checked source external functions as the Wasm/JS global host adapters.

use krusty::fir::DeclarationFlags;
use krusty::ir::{
    IrFile, IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType,
    IrPackageFunction, IrSourceExternalFunction,
};
use krusty::types::{type_name, Ty, TyKind, TypeName};

pub(super) fn realize(ir: &mut IrFile) -> Result<(), String> {
    for external in &ir.source_external_functions {
        let declaration = ir
            .package_functions
            .iter()
            .find(|declaration| declaration.function == external.function)
            .ok_or("an external function without its checked package declaration")?;
        if let Some(recipe) = recipe(declaration, external) {
            if ir.js_externals.insert(external.function, recipe).is_some() {
                return Err(
                    "a source external function with a second JavaScript host declaration".into(),
                );
            }
        }
    }
    Ok(())
}

/// The ordinary global function contract. Unsupported external declarations remain bodyless,
/// so the backend reports its existing explicit unsupported-declaration diagnostic.
fn recipe(
    declaration: &IrPackageFunction,
    external: &IrSourceExternalFunction,
) -> Option<IrJsExternal> {
    if !external.flags.has(DeclarationFlags::EXTERNAL)
        || declaration.context_count != 0
        || declaration.receiver.is_some()
        || declaration.suspend
        || declaration.companion
        || !declaration.type_params.is_empty()
        || declaration.param_defaults.iter().any(|&default| default)
        || declaration.vararg_index.is_some()
    {
        return None;
    }
    if external
        .file_annotations
        .iter()
        .copied()
        .any(requires_separate_host_contract)
        || external
            .annotations
            .iter()
            .any(|annotation| requires_separate_host_contract(annotation.identity))
    {
        return None;
    }
    let mut renamed = external
        .annotations
        .iter()
        .filter(|annotation| annotation.identity == type_name("kotlin/js/JsName"));
    let name = match renamed.next() {
        Some(annotation) => match annotation.string_arguments.as_ref() {
            [name] if renamed.next().is_none() => name.to_string(),
            _ => return None,
        },
        None => declaration.name.clone(),
    };
    let Some(result) = by_value(declaration.ret) else {
        return None;
    };
    let mut callbacks = Vec::new();
    let Some(parameters) = declaration
        .params
        .iter()
        .map(|(_, ty)| crossing(*ty, &mut callbacks))
        .collect::<Option<Vec<_>>>()
    else {
        return None;
    };
    Some(IrJsExternal {
        operation: IrJsExternalOperation::GlobalCall { name },
        parameters,
        result,
        callbacks,
    })
}

/// The provider or target owns these explicit host contracts. Treating their declarations
/// as ordinary global bindings would lose the selected annotation's calling convention.
fn requires_separate_host_contract(identity: TypeName) -> bool {
    identity.starts_with("kotlin/wasm/")
        || [
            "kotlin/JsFun",
            "kotlin/js/JsFun",
            "kotlin/js/JsModule",
            "kotlin/js/JsQualifier",
            "kotlin/js/JsNonModule",
        ]
        .into_iter()
        .any(|annotation| identity == type_name(annotation))
}

fn by_value(ty: Ty) -> Option<IrJsExternalType> {
    IrJsExternalType::crosses_by_value(ty).then_some(IrJsExternalType::Kotlin(ty))
}

fn crossing(ty: Ty, callbacks: &mut Vec<IrJsExternalCallback>) -> Option<IrJsExternalType> {
    let value = ty.non_null();
    let TyKind::Fun(signature) = value.kind() else {
        return by_value(ty);
    };
    if signature.suspend || signature.has_receiver || signature.context_count != 0 {
        return None;
    }
    let parameters = signature
        .params
        .iter()
        .copied()
        .map(by_value)
        .collect::<Option<_>>()?;
    let result = by_value(signature.ret)?;
    Some(IrJsExternalCallback { parameters, result }.register(callbacks, value != ty))
}

#[test]
fn host_annotations_use_the_resolved_qualified_identity() {
    assert!(requires_separate_host_contract(type_name("kotlin/JsFun")));
    assert!(requires_separate_host_contract(type_name(
        "kotlin/js/JsFun"
    )));
    assert!(requires_separate_host_contract(type_name(
        "kotlin/wasm/internal/WasmOp"
    )));
    assert!(requires_separate_host_contract(type_name(
        "kotlin/wasm/WasmImport"
    )));
    assert!(!requires_separate_host_contract(type_name("example/JsFun")));
    assert!(!requires_separate_host_contract(type_name(
        "kotlin/wasmOther/Intrinsic"
    )));
    assert!(!requires_separate_host_contract(type_name(
        "kotlin/js/JsName"
    )));
}
