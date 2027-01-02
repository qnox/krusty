//! Source-level argument compatibility shared by every callable origin.
//!
//! This module owns the boundary between raw argument shapes, SAM/function adaptation, and the
//! common source hierarchy. It deliberately knows nothing about JVM descriptors or which provider
//! supplied a declaration.

use crate::libraries::SemanticPlatform;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

use super::{
    instantiate_slot, semantic_arg_assignable, semantic_sam_signature, CallArgKind, GSigBinds,
    SourceOracle, TypePosition, UnboundSpecialization,
};

/// If `sig` is a function type, return its partially substituted semantic input types. Unbound
/// formals remain symbolic so a postponed lambda body can still contribute inference evidence.
pub(crate) fn function_input_types(
    source: &dyn SymbolSource,
    sig: Ty,
    binds: &GSigBinds,
) -> Vec<Ty> {
    match sig.non_null().kind() {
        TyKind::Fun(signature) => signature
            .params
            .iter()
            .map(|parameter| {
                instantiate_slot(
                    source,
                    None,
                    *parameter,
                    binds,
                    TypePosition::Out,
                    UnboundSpecialization::Preserve,
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The inputs a lambda argument takes for `sig`, partially substituted: see [`super::function_shape`].
pub(crate) fn lambda_input_types(source: &dyn SymbolSource, sig: Ty, binds: &GSigBinds) -> Vec<Ty> {
    super::function_shape(source, sig)
        .and_then(Ty::fun_params)
        .map(|params| {
            params
                .iter()
                .map(|parameter| {
                    instantiate_slot(
                        source,
                        None,
                        *parameter,
                        binds,
                        TypePosition::Out,
                        UnboundSpecialization::Preserve,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether an argument fits a parameter in erased Kotlin terms.
pub(crate) fn arg_fits(parameter: &Ty, argument: &Ty) -> bool {
    parameter == argument
        || matches!(parameter.kind(), TyKind::Obj(name, _)
            if (crate::types::same(name, crate::types::wk::any())
                || crate::types::same(name, crate::types::wk::java_object()))
                && !matches!(argument.kind(), TyKind::Null | TyKind::Nullable(_)))
        || matches!((parameter.fun_arity(), argument.fun_arity()), (Some(expected), Some(actual)) if expected == actual)
        || same_classifier_fits(parameter, argument)
}

/// The erased classifier fit: an argument fits a parameter naming the same classifier, seen
/// through nullability and a Java platform type `C<…>!`. A nullable argument fits only a parameter
/// that admits `null` (`C<…>?` or `C<…>!`).
fn same_classifier_fits(parameter: &Ty, argument: &Ty) -> bool {
    matches!(
        (parameter.non_null().kind(), argument.non_null().kind()),
        (TyKind::Obj(expected, _), TyKind::Obj(actual, _)) if expected == actual
    ) && (parameter.admits_null() || !argument.is_nullable())
}

/// Whether a function-shaped argument can adapt to a functional-interface parameter.
pub(crate) fn sam_arg_matches(
    source: &dyn SymbolSource,
    parameter: Ty,
    argument: &CallArgKind,
) -> bool {
    // A nullable function value converts to a functional interface that admits `null`, and stays
    // `null` through the conversion; it never converts to a non-null interface.
    let function = argument.function_type().or_else(|| {
        let arity = semantic_sam_signature(source, parameter)?.params.len();
        let value = argument
            .implemented_function_type(source, arity)
            .unwrap_or_else(|| argument.ty());
        (value.is_fun()
            || (value.is_nullable() && parameter.admits_null() && value.non_null().is_fun()))
        .then(|| value.non_null())
    });
    let postponed = argument.is_lambda_literal() && argument.ty() == Ty::Error;
    if function.is_none() && !postponed {
        return false;
    }
    let Some(sam) = semantic_sam_signature(source, parameter) else {
        return false;
    };
    let Some(argument_ty) = function else {
        return sam.params.len() <= 1;
    };
    let Some(arity) = argument_ty.fun_arity() else {
        return false;
    };
    if sam.params.len() != usize::from(arity) {
        return false;
    }
    if let TyKind::Fun(function) = argument_ty.non_null().kind() {
        if !sam_parameters_admit(source, &sam.params, &function.params) {
            return false;
        }
    }
    let Some(result) = argument_ty.fun_ret() else {
        return false;
    };
    sam_return_matches(source, sam.ret, result, argument.allows_sam_unit_coercion())
}

/// Whether a function value's parameters take a SAM method's parameters, as a function type's
/// parameters are compared: contravariantly, so `(Int) -> R` does not convert to a method taking
/// `Any?`. A parameter not known yet, or a SAM parameter naming an open type parameter that
/// inference fixes later, does not decide it.
pub(crate) fn sam_parameters_admit(source: &dyn SymbolSource, sam: &[Ty], function: &[Ty]) -> bool {
    sam_parameters_admit_where_open(source, sam, function, Ty::mentions_ty_param)
}

/// [`sam_parameters_admit`] with the caller deciding which SAM parameters are still open: a type
/// parameter the surrounding declaration fixes is a rigid type, which a written lambda parameter
/// must take like any other.
pub(crate) fn sam_parameters_admit_where_open(
    source: &dyn SymbolSource,
    sam: &[Ty],
    function: &[Ty],
    is_open: impl Fn(Ty) -> bool,
) -> bool {
    sam.iter().zip(function).all(|(&sam, &parameter)| {
        parameter == Ty::Error
            || parameter.mentions_pending()
            || is_open(sam)
            || sam.mentions_pending()
            || resolution_subtype(source, sam, parameter)
    })
}

/// Whether a SAM method's `Unit` result discards the function value's own result: the one
/// Unit-coercion rule, for arguments that are lambdas, callable references, or any expression once
/// `unit_conversions_on_arbitrary_expressions` is on.
pub(crate) fn sam_result_is_discarded(expected: Ty, allows_unit_coercion: bool) -> bool {
    expected == Ty::Unit && allows_unit_coercion
}

pub(crate) fn sam_return_matches(
    source: &dyn SymbolSource,
    expected: Ty,
    actual: Ty,
    allows_unit_coercion: bool,
) -> bool {
    if sam_result_is_discarded(expected, allows_unit_coercion)
        || matches!(actual, Ty::Error | Ty::Nothing)
    {
        return true;
    }
    let expected = match expected.kind() {
        TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => bound,
        _ => expected,
    };
    semantic_arg_assignable(source, &expected, &actual)
}

pub(super) fn arg_fits_platform(
    platform: &dyn SemanticPlatform,
    parameter: &Ty,
    argument: &Ty,
) -> bool {
    arg_fits(parameter, argument)
        || parameter
            .fun_arity()
            .zip(platform.function_like_arity(*argument))
            .is_some_and(|(expected, actual)| usize::from(expected) == actual)
}

pub(super) fn arg_fits_source(
    platform: &dyn SemanticPlatform,
    source: &dyn SymbolSource,
    parameter: &Ty,
    argument: &Ty,
) -> bool {
    arg_fits_platform(platform, parameter, argument)
        || semantic_arg_assignable(source, parameter, argument)
        // `null` may constrain a callable-owned formal to `Nothing?`; a fixed enclosing bare type
        // parameter is rejected later by the ordinary checker with its precise diagnostic.
        || (*argument == Ty::Null && parameter.non_null().is_ty_param())
}

/// Whether a parameter can host an implicitly typed lambda before its body is checked.
pub(super) fn untyped_lambda_pertinent(
    platform: &dyn SemanticPlatform,
    source: &dyn SymbolSource,
    parameter: Ty,
) -> bool {
    let shape = parameter.non_null();
    shape.fun_arity().is_some()
        || shape.is_ty_param()
        || shape.is_erased_top()
        || (0..=1)
            .filter_map(|arity| platform.function_type(arity))
            .any(|function| semantic_arg_assignable(source, &shape, &function))
        || sam_arg_matches(source, parameter, &CallArgKind::LambdaLiteral(Ty::Error))
}

/// The common source-hierarchy subtype relation used by resolution and checking.
///
/// A stable source unit answers a ground pair once; see
/// [`crate::symbol_source::GroundSubtypeMemo`].
pub(crate) fn resolution_subtype(source: &dyn SymbolSource, sub: Ty, sup: Ty) -> bool {
    let compute = || {
        crate::assignable::is_subtype(
            &crate::assignable::TyCtx::new(),
            &SourceOracle(source),
            sub,
            sup,
        )
    };
    match source
        .ground_subtype_memo()
        .filter(|_| crate::symbol_source::GroundSubtypeMemo::admits(sub, sup))
    {
        Some(memo) => memo.get_or_compute(
            sub,
            sup,
            source.precise_flexible_lower_constraint(),
            compute,
        ),
        None => compute(),
    }
}

impl super::SymbolResolver<'_> {
    /// [`crate::assignable::can_be_null`] over the declarations this resolver sees.
    pub(crate) fn can_be_null(&self, ty: Ty) -> bool {
        crate::assignable::can_be_null(&SourceOracle(&self.src), ty)
    }

    /// Whether `name` is a member of the non-null view of `receiver`, a receiver that can be null:
    /// what turns a member missing from `receiver` into kotlinc's UNSAFE_CALL.
    pub(crate) fn unsafe_receiver_member_exists(&self, receiver: Ty, name: &str) -> bool {
        let non_null = receiver.non_null().definitely_non_null();
        self.can_be_null(receiver)
            && self
                .resolve_symbol(super::SymRecv::Value(non_null), name, &[], &[])
                .is_some()
    }

    /// Whether a lambda whose shape is not known yet can be passed for `parameter`: a function
    /// type, a SAM interface, a type variable whose bound admits one, or a supertype of every
    /// function type such as `Any`.
    pub(crate) fn admits_function_value(&self, parameter: Ty) -> bool {
        if let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = parameter.non_null().kind() {
            return self.admits_function_value(bound);
        }
        self.functional_expectation(parameter).is_some()
            || resolution_subtype(
                &self.src,
                Ty::fun_with_shape(Vec::new(), Ty::Unit, 0, false, false),
                parameter,
            )
    }
}
