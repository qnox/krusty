//! A receiver lambda of a call with an explicit receiver (`bus.subscribe { send(null) }`) is
//! analyzed under the call's own inference variables, exactly like one of a bare call: its body's
//! calls constrain the callee's open formals, and the solved formals reach overload selection
//! through the argument's type (kotlinc's PCLA). The analysis is the bare call's own operation;
//! this module only reads the selected candidate's shape into it.

use super::postponed_constraints::{DeclaredLambdaParameters, PostponedLambdaTypes};
use super::postponed_lambda_argument::{
    LambdaInlining, PostponedCallSettlement, PostponedCallState, PostponedLambdaArgument,
};
use super::*;

/// The postponed lambdas of one call with an explicit receiver: the shape the selected candidate
/// gave its arguments, the solutions fixed so far, and what the lambdas' bodies constrained.
pub(super) struct ExplicitReceiverPostponed<'a> {
    call: ExprId,
    shape: Option<&'a crate::symbol_resolver::LambdaCallShape>,
    references: Option<&'a lambda_expectation::MemberReferenceShape>,
    label: Option<&'a str>,
    known: crate::symbol_resolver::GSigBinds,
    aggregate: PostponedCallConstraints,
}

pub(super) struct MemberReferenceContext<'a> {
    pub(super) explicit_type_args: &'a [Ty],
    pub(super) expected_result: Option<Ty>,
}

impl<'a> ExplicitReceiverPostponed<'a> {
    pub(super) fn new(
        call: ExprId,
        shape: Option<&'a crate::symbol_resolver::LambdaCallShape>,
        references: Option<&'a lambda_expectation::MemberReferenceShape>,
        label: Option<&'a str>,
    ) -> Self {
        let mut known = crate::symbol_resolver::GSigBinds::default();
        lambda_call_shapes::seed_fixed_input_bindings(
            shape.or(references.map(|references| &references.postponed)),
            &mut known,
        );
        Self {
            call,
            shape,
            references,
            label,
            known,
            aggregate: PostponedCallConstraints::default(),
        }
    }

    fn state(&mut self) -> PostponedCallState<'_> {
        PostponedCallState {
            known: &mut self.known,
            aggregate: &mut self.aggregate,
        }
    }

    /// A fixed member shape supplies inputs, while its unfixed covariant outputs are inferred
    /// from the selected reference's return type.
    pub(super) fn check_member_reference(
        &mut self,
        checker: &mut Checker<'_>,
        scope: &CheckerScope<'_>,
        (argument, index): (ExprId, usize),
        context: MemberReferenceContext<'_>,
    ) -> Option<Ty> {
        let shape = self.references?;
        let signature = &shape.signature;
        let parameter = *shape.parameter_indices.get(index)?;
        let declared = *shape.postponed.argument_parameters.get(index)?;
        checker.functional_parameter_shape(declared)?;
        let source = checker.fed_source();
        let fixed = context
            .expected_result
            .map_or_else(Default::default, |expected| {
                crate::symbol_resolver::expected_result_equality_formals(
                    &source,
                    signature,
                    expected,
                    &self.known,
                )
            });
        // Earlier references provide lower bounds. They can supply input types for this
        // reference, while a covariant or lower-bounded result remains open for its own contribution.
        let bindings = crate::symbol_resolver::callable_reference_expected_bindings(
            &source,
            signature,
            parameter,
            context.explicit_type_args,
            &self.known,
            &fixed,
        );
        let typed = shape
            .postponed
            .argument_parameters
            .iter()
            .copied()
            .zip(shape.typed_arguments.iter().copied())
            .collect::<Vec<_>>();
        let super::lambda_call_shapes::open_reference_result::ReferenceExpectation {
            expected: expect,
            open_formals: open,
            open_result_declared,
        } = super::lambda_call_shapes::open_reference_result::reference_expected_type(
            signature,
            declared,
            context.explicit_type_args,
            &bindings,
            &fixed,
            &typed,
        );
        let expected = checker
            .functional_parameter_shape(expect)
            .unwrap_or_else(|| expect.non_null());
        if !ty_mentions_param(expected, &open) {
            let original = shape.parameter_type(index, &shape.postponed.fixed_input_bindings)?;
            if original == expect {
                return None;
            }
            checker.record_reference_own_formals(argument, &signature.formals);
            checker.record_reference_type_variable_inputs(argument, declared);
            let target = if expect.non_null().is_fun() {
                expect
            } else {
                expected
            };
            return Some(checker.expr_expected(scope, argument, target));
        }
        checker.record_reference_own_formals(argument, &signature.formals);
        checker.record_reference_type_variable_inputs(argument, declared);
        let (nominal, function) = checker.check_postponed_reference_argument(
            scope,
            (self.call, argument),
            &open,
            (expected, open_result_declared),
            &mut self.aggregate,
        );
        checker.record_reference_argument_bindings(
            (signature, parameter, declared),
            (None, true),
            context.explicit_type_args,
            CallArgKind::FunctionValue {
                nominal,
                function,
                allows_unit_coercion: true,
            },
            (&mut self.known, None),
        );
        Some(function)
    }

    /// Check the lambda `argument` (the call's `index`th) under the call's inference variables, or
    /// `None` when the candidate's shape leaves its expected type no open formal: such a lambda is
    /// an ordinary closed one and takes the ordinary argument path.
    pub(super) fn check_lambda(
        &mut self,
        checker: &mut Checker<'_>,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        index: usize,
    ) -> Option<Ty> {
        let shape = self.shape?;
        // A shape that publishes no lambda inputs for this argument describes a parameter that
        // is not function-typed.
        let inputs = shape.param_types.as_ref()?.get(index)?;
        checker.fix_postponed_lambda_inputs(
            &shape.generic_formals,
            inputs,
            &mut self.aggregate,
            &mut self.known,
        );
        let substitute = |ty: Ty| crate::types::ty_subst_keep_unbound_closed(ty, &self.known);
        let expected = shape
            .expected_types
            .as_ref()?
            .get(index)
            .copied()
            .flatten()
            .map(substitute)?;
        let TyKind::Fun(function) = expected.non_null().kind() else {
            return None;
        };
        let types = PostponedLambdaTypes {
            parameters: inputs.iter().copied().map(substitute).collect(),
            expected: Some(expected),
            fixed: shape
                .fixed_expected_types
                .as_ref()
                .and_then(|types| types.get(index))
                .copied()
                .flatten(),
            receiver: shape
                .receivers
                .as_ref()
                .and_then(|receivers| receivers.get(index))
                .copied()
                .flatten()
                .map(substitute),
        };
        let open_formals = shape
            .generic_formals
            .iter()
            .filter(|formal| !self.known.contains_key(formal.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        if !PostponedCallConstraints::lambda_collects(
            checker.postponed_call_site(self.call, argument),
            &open_formals,
            &types,
        ) {
            return None;
        }
        // The selected parameter's modifier says whether the body shares the caller's frame; a
        // declaration that publishes none never grants it.
        let inlined = shape.inlines_argument(index).unwrap_or(false);
        Some(checker.check_postponed_lambda_argument(
            scope,
            PostponedLambdaArgument {
                call: self.call,
                argument,
                label: self.label,
                formals: &shape.generic_formals,
                declared: shape.argument_parameters.get(index).copied(),
                expected_only: &shape.expected_only_formals,
                types,
                context_count: function.context_count,
                suspend: function.suspend,
                inlining: LambdaInlining {
                    argument_inlined: inlined,
                    allows_mutation: inlined,
                },
            },
            self.state(),
        ))
    }

    /// Settle the variables the call's lambdas constrained and give selection the solved argument
    /// types.
    pub(super) fn settle(
        &mut self,
        checker: &mut Checker<'_>,
        scope: &CheckerScope<'_>,
        (name, expected): (&str, Option<Ty>),
        arg_tys: &mut [Ty],
    ) {
        let Expr::Call { args, .. } = checker.file.expr(self.call).clone() else {
            return;
        };
        let shape = self.shape;
        checker.settle_postponed_call_arguments(
            scope,
            PostponedCallSettlement {
                call: self.call,
                name,
                label: Some(name),
                arguments: &args,
                shape: shape.or(self.references.map(|references| &references.postponed)),
                known_signature: None,
                parameter_by_argument: None,
                declared: shape.map(|shape| DeclaredLambdaParameters {
                    formals: &shape.generic_formals,
                    parameters: &shape.argument_parameters,
                }),
                expected,
            },
            arg_tys,
            self.state(),
        );
        // A formal no lambda solved leaves those bodies checked against open variables only, where
        // an unresolved member is not final; selection checks them against the formals.
        if checker
            .unbound_value_lambda_call_formals
            .contains_key(&self.call)
        {
            for (index, argument_ty) in arg_tys.iter().enumerate() {
                if argument_ty.mentions_ty_param()
                    && args.get(index).is_some_and(|argument| {
                        matches!(checker.file.expr(*argument), Expr::Lambda { .. })
                    })
                {
                    checker.provisional_postponed_lambdas.insert(args[index]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::resolve::tests::oks;

    #[test]
    fn explicit_receiver_extension_lambda_infers_the_builder_variable_from_null() {
        oks(r#"
class Scope<T> { fun send(value: T) {} }
class Flow<T>
fun <T> Flow<*>.collect(block: Scope<T>.() -> Unit): Flow<T> = Flow<T>()
@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
fun <T> exact(value: @kotlin.internal.Exact T) {}
fun use(source: Flow<Int>) {
    val flow = source.collect { send(null) }
    exact<Flow<Nothing?>>(flow)
}
"#);
    }

    #[test]
    fn explicit_receiver_member_lambda_infers_the_builder_variable_from_null() {
        oks(r#"
class Scope<T> { fun send(value: T) {} }
class Flow<T>
class Bus { fun <T> subscribe(block: Scope<T>.() -> Unit): Flow<T> = Flow<T>() }
@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
fun <T> exact(value: @kotlin.internal.Exact T) {}
fun use(bus: Bus) {
    val flow = bus.subscribe { send(null) }
    exact<Flow<Nothing?>>(flow)
}
"#);
    }

    #[test]
    fn explicit_receiver_lambda_joins_a_null_and_a_value_into_a_nullable_variable() {
        oks(r#"
class Scope<T> { fun send(value: T) {} }
class Flow<T>
class Bus { fun <T> subscribe(block: Scope<T>.() -> Unit): Flow<T> = Flow<T>() }
fun <T, R : Any> Flow<T>.mapNotNull(transform: (T) -> R?): Flow<R> = Flow<R>()
fun length(value: String?): Int? = value?.length
fun use(bus: Bus): Flow<Int> =
    bus.subscribe {
        send(null)
        send("value")
    }.mapNotNull { length(it) }
"#);
    }

    #[test]
    fn explicit_receiver_anonymous_function_spells_the_receiver_as_its_first_parameter() {
        oks(r#"
class Bus { fun <T> use(block: String.() -> T): T = "".block() }
fun use(bus: Bus): Int = bus.use(fun(s) = s.length)
"#);
    }

    #[test]
    fn explicit_receiver_member_lambda_follows_a_leading_non_lambda_argument() {
        oks(r#"
class Scope<T> { fun send(value: T) {} }
class Flow<T>
class Bus { fun <T> subscribe(tag: Int, block: Scope<T>.() -> Unit): Flow<T> = Flow<T>() }
@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
fun <T> exact(value: @kotlin.internal.Exact T) {}
fun use(bus: Bus) {
    val flow = bus.subscribe(1) { send(null) }
    exact<Flow<Nothing?>>(flow)
}
"#);
    }

    #[test]
    fn explicit_receiver_member_lambda_follows_named_arguments_in_any_order() {
        oks(r#"
class Scope<T> { fun send(value: T) {} }
class Flow<T>
class Bus { fun <T> subscribe(tag: Int, block: Scope<T>.() -> Unit): Flow<T> = Flow<T>() }
@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
fun <T> exact(value: @kotlin.internal.Exact T) {}
fun use(bus: Bus) {
    val flow = bus.subscribe(block = { send(null) }, tag = 1)
    exact<Flow<Nothing?>>(flow)
}
"#);
    }

    #[test]
    fn explicit_receiver_member_lambda_packed_into_a_vararg_of_function_type() {
        oks(r#"
class Scope<T> { fun send(value: T) {} }
class Bus { fun <T> subscribe(vararg blocks: Scope<T>.() -> Unit): Int = blocks.size }
fun use(bus: Bus): Int = bus.subscribe({ send(null) }, { send("x") })
"#);
    }
}
