//! Inference checks for parameters typed as definitely non-null (`T & Any`).

use crate::ast::ExprId;
use crate::libraries::{FunctionInfo, GenericSig};
use crate::types::{ty_mentions_param, type_parameter_source_name, Ty, TyKind};

/// Whether `ty` can supply only the null reference (`Nothing?` or literal null).
pub(super) fn null_only_type(ty: Ty) -> bool {
    ty == Ty::Null || matches!(ty.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing)
}

/// Returns the unfixed formal parameter name when `parameter` is a `DefinitelyNotNull` type
/// parameter reference that has not already been bound.
pub(super) fn formal_for_parameter(
    signature: &GenericSig,
    parameter: usize,
    fixed: impl FnOnce(usize) -> bool,
) -> Option<String> {
    let TyKind::DefinitelyNotNull(inner) = (*signature.params.get(parameter)?).kind() else {
        return None;
    };
    let (TyKind::TyParam(formal, _) | TyKind::Var(formal, _)) = inner.kind() else {
        return None;
    };
    let formal_index = signature
        .formals
        .iter()
        .position(|candidate| candidate == formal)?;
    (!fixed(formal_index)).then(|| type_parameter_source_name(formal.as_str()).to_string())
}

/// Finds an unfixed type parameter required to be definitely non-null at a `null`-only call
/// argument when no other call argument provides non-null evidence for that formal.
pub(super) fn uninferrable_formal_from_null_arguments(
    expr_types: &[Ty],
    selected: &FunctionInfo,
    args: &[ExprId],
    argument_names: Option<&[Option<String>]>,
    trailing_lambda: bool,
    explicit_type_argument_count: usize,
) -> Option<String> {
    let signature = selected.generic_sig.as_ref()?;
    let mapped = super::unshaped_lambdas::argument_signature_parameters(
        selected,
        args,
        argument_names,
        trailing_lambda,
    )?;
    mapped.iter().find_map(|&(parameter, argument)| {
        if !null_only_type(expr_types[argument.0 as usize]) {
            return None;
        }
        let formal = formal_for_parameter(signature, parameter, |formal_index| {
            formal_index < explicit_type_argument_count
        })?;
        // Another argument's type is evidence for the formal, so inference is not left open:
        // the null is then only an argument that does not fit the solved parameter.
        let TyKind::DefinitelyNotNull(inner) = signature.params.get(parameter)?.kind() else {
            return None;
        };
        let (TyKind::TyParam(declared, _) | TyKind::Var(declared, _)) = inner.kind() else {
            return None;
        };
        let evidenced = mapped.iter().any(|&(other, other_argument)| {
            other != parameter
                && !null_only_type(expr_types[other_argument.0 as usize])
                && signature
                    .params
                    .get(other)
                    .is_some_and(|ty| ty_mentions_param(*ty, std::slice::from_ref(&declared)))
        });
        (!evidenced).then_some(formal)
    })
}
