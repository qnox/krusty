//! Checked source declarations for the JavaScript host's global function adapters.

use crate::fir::{DeclarationFlags, ResolvedCallableHeader, ResolvedModuleIndex};
use crate::ir::{
    IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType, IrStaticPlacement,
};
use crate::types::{type_name, Ty, TyKind, TypeName};

use super::FirFileLoweringFailure;

/// The ordinary global function contract. Unsupported external declarations remain bodyless,
/// so the backend reports its existing explicit unsupported-declaration diagnostic.
pub(super) fn recipe(
    index: &ResolvedModuleIndex,
    callable: ResolvedCallableHeader,
) -> Result<Option<IrJsExternal>, FirFileLoweringFailure> {
    if callable.shape.context_parameter_count != 0 || callable.shape.extension_receiver.is_some() {
        return Ok(None);
    }
    let (declaration, _) = super::module_declarations::module_callable_record(index, callable.id)?;
    if declaration.owner.is_some()
        || declaration.placement != IrStaticPlacement::Package
        || declaration.flags.has(DeclarationFlags::SUSPEND)
        || declaration.flags.has(DeclarationFlags::COMPANION)
        || !declaration.type_parameters.is_empty()
        || !declaration.default_parameters.is_empty()
        || declaration.vararg_parameter.is_some()
    {
        return Ok(None);
    }
    if index
        .file_applied_annotations(declaration.source.source)
        .iter()
        .any(|annotation| requires_separate_host_contract(annotation.annotation))
        || declaration
            .annotations
            .iter()
            .any(|annotation| requires_separate_host_contract(annotation.identity))
    {
        return Ok(None);
    }
    let mut renamed = declaration
        .annotations
        .iter()
        .filter(|annotation| annotation.identity == type_name("kotlin/js/JsName"));
    let name = match renamed.next() {
        Some(annotation) => match annotation.string_arguments.as_ref() {
            [name] if renamed.next().is_none() => name.to_string(),
            _ => return Ok(None),
        },
        None => declaration.name.into(),
    };
    let Some(result) = by_value(declaration.result) else {
        return Ok(None);
    };
    let mut callbacks = Vec::new();
    let Some(parameters) = declaration
        .parameters
        .iter()
        .map(|&ty| crossing(ty, &mut callbacks))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    Ok(Some(IrJsExternal {
        operation: IrJsExternalOperation::GlobalCall { name },
        parameters,
        result,
        callbacks,
    }))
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
