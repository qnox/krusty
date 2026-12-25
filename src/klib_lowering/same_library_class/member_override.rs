//! The override edge a materialized class member draws to a declaration it overrides, and the
//! substitution that applies the declaring type's parameters to its signature.

use super::mismatch;
use super::KlibBodyDeclineReason;
use crate::fx_hash::HashMap;
use crate::libraries::KlibDependencyCallable;
use crate::types::{Ty, TypeName};

/// An overridden member, joined by its checked dependency identity.
///
/// `declared_*` is the declaration's signature with its own type parameters. `applied_*` is that
/// signature after substituting the implementing type's supertype arguments. Neither is the
/// implementation member's signature.
pub(in crate::klib_lowering) struct MemberOverride {
    pub(in crate::klib_lowering) identity: KlibDependencyCallable,
    pub(in crate::klib_lowering) owner: TypeName,
    pub(in crate::klib_lowering) declared_parameters: Vec<Ty>,
    pub(in crate::klib_lowering) declared_parameter_identities:
        Vec<crate::fir::ResolvedParameterIdentity>,
    pub(in crate::klib_lowering) declared_result: Ty,
    pub(in crate::klib_lowering) applied_parameters: Vec<Ty>,
    pub(in crate::klib_lowering) applied_result: Ty,
    pub(in crate::klib_lowering) semantic_role: Option<crate::types::SemanticCallRole>,
    pub(in crate::klib_lowering) is_interface: bool,
    pub(in crate::klib_lowering) suspend: bool,
}

/// `parameters` and `result` after substituting each declaring type parameter in `formals` with
/// the supertype argument in the same position. A parameter the arguments do not mention stays.
/// The two lists are one substitution: a different count is not a signature.
pub(in crate::klib_lowering) fn substitute_applied_signature(
    parameters: &[Ty],
    result: Ty,
    formals: &[Ty],
    arguments: &[Ty],
) -> Result<(Vec<Ty>, Ty), KlibBodyDeclineReason> {
    if formals.len() != arguments.len() {
        return Err(mismatch(
            "an override's declaring type has another number of type arguments",
        ));
    }
    if formals.is_empty() {
        return Ok((parameters.to_vec(), result));
    }
    let mut bindings = HashMap::default();
    for (formal, argument) in formals.iter().copied().zip(arguments.iter().copied()) {
        let Some(name) = formal.ty_param_name() else {
            return Err(mismatch(
                "a declaring type parameter is not a type parameter",
            ));
        };
        if bindings
            .insert(crate::types::TyParamName::new(name), argument)
            .is_some()
        {
            return Err(mismatch("a declaring type repeats a type parameter"));
        }
    }
    Ok((
        parameters
            .iter()
            .copied()
            .map(|parameter| crate::types::ty_subst_applied_arguments(parameter, &bindings))
            .collect(),
        crate::types::ty_subst_applied_arguments(result, &bindings),
    ))
}
