//! A callable reference's result position, open over what a call's other arguments bound.
//!
//! In `list.fold(Empty, Context::plus)` the initial value gives `R` the lower bound `Empty`. That
//! is what the reference's receiver has to accept, but the result `R` is a supertype of it that the
//! referenced `plus` still supplies. Holding the result to `Empty` rejects every overload.

use super::*;

impl Checker<'_> {
    /// Whether a callable reference fits once it contributes to a result that the call's other
    /// arguments bind only from below. The inputs stay as `expected` has them and the result is
    /// left as `declared` names the callee's variable.
    pub(super) fn reference_fits_with_open_result(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        (declared, lower_bounded): (Option<Ty>, &[crate::types::TyParamName]),
        expected: Option<Ty>,
    ) -> bool {
        let Expr::CallableRef { receiver, name } = self.file.expr(argument) else {
            return false;
        };
        let (Some(declared), Some(expected)) = (declared, expected) else {
            return false;
        };
        let (TyKind::Fun(declared), TyKind::Fun(expected)) =
            (declared.non_null().kind(), expected.non_null().kind())
        else {
            return false;
        };
        if !ty_mentions_param(declared.ret, lower_bounded) {
            return false;
        }
        let open = Ty::fun_with_shape(
            expected.params.clone(),
            declared.ret,
            expected.context_count,
            expected.has_receiver,
            expected.suspend,
        );
        let Some(receiver) = receiver else {
            return self.callable_reference_adapts_to(scope, argument, open);
        };
        let TyKind::Fun(open) = open.kind() else {
            unreachable!("a function type with an open result")
        };
        self.receiver_qualified_callable_reference_adapts_to(scope, *receiver, name, open)
            == Some(true)
    }

    /// The expected parameter type and still-open formals of a callable-reference argument in a
    /// source or provider call whose non-reference arguments may only bound its result from below.
    pub(in crate::resolve) fn known_callable_reference_expectation(
        &self,
        generic: &crate::libraries::GenericSig,
        pi: usize,
        (args, argument_parameters, packed_vararg): (&[ExprId], Option<&[usize]>, bool),
        explicit_type_args: &[Ty],
        known_generic_bindings: &crate::symbol_resolver::GSigBinds,
        callable_reference_constraints: &crate::fx_hash::HashSet<crate::types::TyParamName>,
        is_callable_ref: bool,
    ) -> Option<ReferenceExpectation> {
        let source = self.fed_source();
        let expected_bindings = crate::symbol_resolver::callable_reference_expected_bindings(
            &source,
            generic,
            pi,
            explicit_type_args,
            known_generic_bindings,
            callable_reference_constraints,
        );
        let declared = packed_vararg_element(*generic.params.get(pi)?, packed_vararg);
        if !is_callable_ref {
            let expected =
                crate::symbol_resolver::ty_subst_keep_unbound(declared, &expected_bindings);
            return Some(ReferenceExpectation {
                expected,
                open_formals: Vec::new(),
                open_result_declared: None,
            });
        }
        let typed = args
            .iter()
            .enumerate()
            .filter_map(|(index, &arg)| {
                let parameter = argument_parameters
                    .and_then(|parameters| parameters.get(index).copied())
                    .unwrap_or(index);
                generic.params.get(parameter).map(|&param| {
                    (
                        param,
                        !matches!(
                            self.file.expr(arg),
                            Expr::Lambda { .. } | Expr::CallableRef { .. }
                        ),
                    )
                })
            })
            .collect::<Vec<_>>();
        Some(reference_expected_type(
            generic,
            declared,
            explicit_type_args,
            &expected_bindings,
            callable_reference_constraints,
            &typed,
        ))
    }

    pub(in crate::resolve) fn check_shaped_extension_callable_ref(
        &mut self,
        scope: &CheckerScope<'_>,
        (argument, index): (ExprId, usize),
        module_expected: Option<Ty>,
        extension_expected: Option<Ty>,
        argument_lambda_shape: Option<&crate::symbol_resolver::LambdaCallShape>,
    ) -> Option<Ty> {
        let (expected, open_declared) =
            module_expected
                .map(|expected| (expected, None))
                .or_else(|| {
                    let expected = extension_expected?;
                    let open = argument_lambda_shape
                        .and_then(|shape| shape_open_result_declared(shape, index, expected));
                    Some((expected, open))
                })?;
        Some(
            self.with_open_reference_declared_shape(argument, open_declared, |checker| {
                checker.expr_expected(scope, argument, expected)
            }),
        )
    }

    pub(in crate::resolve) fn with_open_reference_declared_shape<R>(
        &mut self,
        argument: ExprId,
        declared: Option<Ty>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let shape = declared.and_then(|ty| match ty.non_null().kind() {
            TyKind::Fun(signature) => Some((argument, signature)),
            _ => None,
        });
        let previous = std::mem::replace(&mut self.active_open_reference_declared_shape, shape);
        let result = run(self);
        self.active_open_reference_declared_shape = previous;
        result
    }
}

pub(in crate::resolve) struct ReferenceExpectation {
    pub(in crate::resolve) expected: Ty,
    pub(in crate::resolve) open_formals: Vec<crate::types::TyParamName>,
    pub(in crate::resolve) open_result_declared: Option<Ty>,
}

fn open_result_declared_shape(
    declared: Ty,
    bindings: &crate::symbol_resolver::GSigBinds,
    lower_bounded: &[crate::types::TyParamName],
) -> Option<Ty> {
    if lower_bounded.is_empty() {
        return None;
    }
    let TyKind::Fun(function) = declared.non_null().kind() else {
        return None;
    };
    if !ty_mentions_param(function.ret, lower_bounded) {
        return None;
    }
    let mut open = bindings.clone();
    for formal in lower_bounded {
        if ty_mentions_param(function.ret, std::slice::from_ref(formal)) {
            open.remove(formal.as_str());
        }
    }
    Some(substitute_reference_parameter(declared, &open, &open, &[]))
}

pub(in crate::resolve) fn shape_open_result_declared(
    shape: &crate::symbol_resolver::LambdaCallShape,
    index: usize,
    expected: Ty,
) -> Option<Ty> {
    let declared = *shape.argument_parameters.get(index)?;
    let TyKind::Fun(function) = expected.non_null().kind() else {
        return None;
    };
    let lower_bounded = shape
        .generic_formals
        .iter()
        .filter(|formal| {
            shape.fixed_input_bindings.contains_key(formal.as_str())
                && ty_mentions_param(function.ret, std::slice::from_ref(*formal))
        })
        .cloned()
        .collect::<Vec<_>>();
    open_result_declared_shape(declared, &shape.fixed_input_bindings, &lower_bounded)
}

/// Substitute `declared`'s inputs with `input_bindings` and its result with `output_bindings`,
/// leaving any variable in `lower_bounded` open in the result so a callable reference still
/// contributes to it.
pub(in crate::resolve) fn substitute_reference_parameter(
    declared: Ty,
    input_bindings: &crate::symbol_resolver::GSigBinds,
    output_bindings: &crate::symbol_resolver::GSigBinds,
    lower_bounded: &[crate::types::TyParamName],
) -> Ty {
    let subst = |ty, binds: &crate::symbol_resolver::GSigBinds| {
        crate::symbol_resolver::ty_subst_keep_unbound(ty, binds)
    };
    let wrapper = match declared.kind() {
        TyKind::Nullable(_) => Some(Ty::nullable as fn(Ty) -> Ty),
        TyKind::PlatformNullable(_) => Some(Ty::platform_nullable as fn(Ty) -> Ty),
        TyKind::MutabilityFlexible(_) => Some(Ty::mutability_flexible as fn(Ty) -> Ty),
        _ => None,
    };
    let TyKind::Fun(function) = declared.non_null().kind() else {
        return subst(declared, output_bindings);
    };
    let params = function
        .params
        .iter()
        .map(|parameter| subst(*parameter, input_bindings))
        .collect();
    let ret = if !lower_bounded.is_empty() && ty_mentions_param(function.ret, lower_bounded) {
        let mut open = output_bindings.clone();
        for formal in lower_bounded {
            if ty_mentions_param(function.ret, std::slice::from_ref(formal)) {
                open.remove(formal.as_str());
            }
        }
        subst(function.ret, &open)
    } else {
        subst(function.ret, output_bindings)
    };
    let callable = function.with_components(params, ret);
    wrapper.map_or(callable, |wrap| wrap(callable))
}

/// The substituted expectation and still-open formals of a callable-reference parameter.
pub(in crate::resolve) fn reference_expected_type(
    signature: &crate::libraries::GenericSig,
    declared: Ty,
    type_arguments: &[Ty],
    bindings: &crate::symbol_resolver::GSigBinds,
    fixed: &crate::fx_hash::HashSet<crate::types::TyParamName>,
    arguments: &[(Ty, bool)],
) -> ReferenceExpectation {
    let lower_bounded = lower_bounded_formals(signature, type_arguments, arguments)
        .into_iter()
        .filter(|formal| !fixed.contains(formal))
        .collect::<Vec<_>>();
    let expected = substitute_reference_parameter(declared, bindings, bindings, &lower_bounded);
    let open_formals = signature
        .formals
        .iter()
        .copied()
        .filter(|formal| {
            !bindings.contains_key(formal.as_str())
                || (lower_bounded.contains(formal)
                    && ty_mentions_param(expected, std::slice::from_ref(formal)))
        })
        .collect();
    ReferenceExpectation {
        expected,
        open_formals,
        open_result_declared: open_result_declared_shape(declared, bindings, &lower_bounded),
    }
}

/// The callee variables that only arguments bound, and only from below: some typed argument's
/// parameter is the bare variable, none mentions it any other way, the receiver does not mention
/// it, and no explicit type argument names it. `arguments` pairs each argument's declared parameter
/// with whether the argument is already typed.
pub(super) fn lower_bounded_formals(
    signature: &crate::libraries::GenericSig,
    type_arguments: &[Ty],
    arguments: &[(Ty, bool)],
) -> Vec<crate::types::TyParamName> {
    signature
        .formals
        .iter()
        .enumerate()
        .filter(|(index, formal)| {
            let formal = std::slice::from_ref(*formal);
            let explicit = type_arguments
                .get(*index)
                .is_some_and(|ty| *ty != Ty::Error);
            let receiver = signature
                .receiver
                .is_some_and(|receiver| ty_mentions_param(receiver, formal));
            let mut mentions = arguments
                .iter()
                .filter(|(declared, typed)| *typed && ty_mentions_param(*declared, formal))
                .peekable();
            !explicit
                && !receiver
                && mentions.peek().is_some()
                && mentions.all(|(declared, _)| {
                    declared.non_null().ty_param_name() == Some(formal[0].as_str())
                })
        })
        .map(|(_, formal)| *formal)
        .collect()
}
