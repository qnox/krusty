//! The shape of a prepared inline copy, as Kotlin 2.4 serializes one into
//! `default/ir_inlinable_functions/`: a private package-level copy of the inline function whose
//! dispatch receiver is its first regular parameter, `<this>`, and whose non-reified type
//! parameters are erased wherever a value's type names them, each to the erasure the frontend
//! recorded on it. The
//! copy's own identity is signed from that shape; the declaration table still keys it by the
//! original declaration's identity.

use crate::ir::{FunId, IrFile, IrTypeParameter};
use crate::metadata::semantic::{KotlinFunctionTypeShape, KotlinType};
use crate::types::{Ty, TyKind};

/// The types a prepared copy writes for the type parameters `parameters` of a function's checked
/// signature: each non-reified one, by name, as its recorded erasure
/// ([`IrTypeParameter::erased_upper_bound`]). `None` when one has no class erasure.
pub(super) fn erasures(parameters: &[IrTypeParameter]) -> Option<Vec<(String, Ty)>> {
    parameters
        .iter()
        .filter(|parameter| !parameter.reified)
        .map(|parameter| {
            Some((
                parameter.semantic_name.clone(),
                parameter.erased_upper_bound?,
            ))
        })
        .collect()
}

/// `ty` as a prepared copy writes it, given `erasures`: an erased type parameter's occurrence is
/// its bound, nullable where the occurrence is. Other types are written as they are; the type
/// table erases their arguments as it writes each one.
pub(super) fn erase(ty: Ty, erasures: &[(String, Ty)]) -> Ty {
    let (inner, nullable) = match ty.kind() {
        TyKind::Nullable(inner) => (inner, true),
        _ => (ty, false),
    };
    let TyKind::TyParam(name, _) = inner.kind() else {
        return ty;
    };
    match erasures
        .iter()
        .find(|(parameter, _)| parameter == name.as_str())
    {
        Some((_, bound)) if nullable => Ty::nullable(*bound),
        Some((_, bound)) => *bound,
        None => ty,
    }
}

/// The erasure of each type parameter of `function` as its prepared copy's signature names it,
/// parallel to the metadata `formals` count: `None` for a reified one. `None` overall when a
/// non-reified one has no class erasure, or the checked signature disagrees with the metadata.
pub(super) fn signature_erasures(
    ir: &IrFile,
    function: FunId,
    formals: usize,
) -> Option<Vec<Option<KotlinType>>> {
    let parameters: Vec<&IrTypeParameter> = ir
        .signatures
        .get(&function)
        .map(|signature| signature.declared_type_parameters().collect())
        .unwrap_or_default();
    if parameters.len() != formals {
        return None;
    }
    parameters
        .into_iter()
        .map(|parameter| {
            if parameter.reified {
                return Some(None);
            }
            erased_class(parameter.erased_upper_bound?).map(Some)
        })
        .collect()
}

/// An erasure, the class of a bound with star-projected arguments, as metadata spells it.
fn erased_class(erased: Ty) -> Option<KotlinType> {
    let (inner, nullable) = match erased.kind() {
        TyKind::Nullable(inner) => (inner, true),
        _ => (erased, false),
    };
    let TyKind::Obj(class, args) = inner.kind() else {
        return None;
    };
    Some(KotlinType::Class {
        // The signature is serialized text: the name is rendered at that boundary.
        internal: class.render(),
        args: vec![KotlinType::Star; args.len()],
        nullable,
        shape: KotlinFunctionTypeShape::default(),
    })
}
