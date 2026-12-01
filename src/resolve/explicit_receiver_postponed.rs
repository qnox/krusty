//! A receiver lambda of a call with an explicit receiver (`bus.subscribe { send(null) }`) is
//! analyzed under the call's own inference variables, exactly like one of a bare call: its body's
//! calls constrain the callee's open formals, and the solved formals reach overload selection
//! through the argument's type (kotlinc's PCLA).

use super::postponed_constraints::PostponedRefinementSite;
use super::*;

/// One lambda argument of an explicit-receiver call, with the shape the selected candidate gave it.
pub(super) struct ExplicitReceiverLambda<'a> {
    pub(super) call: ExprId,
    pub(super) argument: ExprId,
    pub(super) index: usize,
    pub(super) shape: Option<&'a crate::symbol_resolver::LambdaCallShape>,
    pub(super) label: Option<&'a str>,
}

impl Checker<'_> {
    /// Check `lambda` under the call's inference variables, or `None` when the selected candidate
    /// gave it no shape or no formal is still open in its shape (an ordinary closed lambda).
    pub(super) fn check_explicit_receiver_postponed_lambda(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExplicitReceiverLambda<'_>,
        aggregate: &mut PostponedCallConstraints,
    ) -> Option<Ty> {
        let ExplicitReceiverLambda {
            call,
            argument,
            index,
            shape,
            label,
        } = lambda;
        let shape = shape?;
        let parameters = shape.param_types.as_ref()?.get(index)?;
        let expected = shape
            .expected_types
            .as_ref()?
            .get(index)
            .copied()
            .flatten()?;
        let declared = *shape.argument_parameters.get(index)?;
        let mut known = crate::symbol_resolver::GSigBinds::default();
        lambda_call_shapes::seed_fixed_input_bindings(Some(shape), &mut known);
        let formals = shape
            .generic_formals
            .iter()
            .filter(|formal| !known.contains_key(formal.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        let receiver = shape
            .receivers
            .as_ref()
            .and_then(|receivers| receivers.get(index))
            .copied()
            .flatten();
        let context_count = shape
            .context_counts
            .as_ref()
            .and_then(|counts| counts.get(index))
            .copied()
            .unwrap_or_default()
            .min(parameters.len());
        // An anonymous function may spell the receiver as its first parameter; the shared layout
        // decides whether the receiver is implicit or a value parameter.
        let receiver = receiver.and_then(|receiver| {
            lambda_expectation::FunctionLambdaInputLayout::new(
                self.file,
                argument,
                parameters,
                context_count,
                true,
            )
            .receiver
            .map(|_| receiver)
        });
        let substitute = |ty: Ty| crate::types::ty_subst_keep_unbound_closed(ty, &known);
        let (entered, collects) = PostponedCallConstraints::enter_lambda(
            self.postponed_call_site(call, argument),
            &mut self.postponed_call_constraints,
            &formals,
            PostponedLambdaTypes {
                parameters: parameters.iter().copied().map(substitute).collect(),
                expected: Some(substitute(expected)),
                fixed: None,
                receiver: receiver.map(substitute),
            },
        );
        if !collects {
            return None;
        }
        let value_start = context_count + usize::from(entered.receiver.is_some());
        let TyKind::Fun(function) = expected.non_null().kind() else {
            return None;
        };
        let coerce_return_to_unit = function.ret == Ty::Unit;
        let checked = self.with_argument_lambda(
            argument,
            shape.inlines_argument(index).unwrap_or(false),
            |checker| {
                checker.check_lambda_with_implicit_receivers_and_return_labeled(
                    scope,
                    argument,
                    LambdaShape {
                        context_types: &entered.parameters[..context_count],
                        extension_receiver: entered.receiver,
                        value_types: entered.parameters.get(value_start..).unwrap_or_default(),
                    },
                    label,
                    LambdaCheckMode {
                        suspend: function.suspend,
                        coerce_return_to_unit,
                        result_constraint: LambdaResultConstraint::Open,
                    },
                )
            },
        );
        let frame = self
            .postponed_call_constraints
            .pop()
            .expect("postponed lambda binding frame");
        let checked = self.merge_postponed_function_argument(argument, checked, aggregate, frame);
        aggregate.constrain_function_result(
            &self.fed_source(),
            argument,
            &formals,
            declared,
            crate::types::ty_declared_at_call(checked, self.call_site(call)),
        );
        Some(checked)
    }
}

impl Checker<'_> {
    /// Solve the variables the call's lambdas constrained and give selection the solved argument
    /// types, so a formal only the lambdas speak about reaches the call's result.
    pub(super) fn solve_explicit_receiver_postponed_lambdas(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, name): (ExprId, &str),
        shape: Option<&crate::symbol_resolver::LambdaCallShape>,
        arg_tys: &mut [Ty],
        aggregate: &mut PostponedCallConstraints,
    ) {
        let Expr::Call { args, .. } = self.file.expr(call).clone() else {
            return;
        };
        let mut known = crate::symbol_resolver::GSigBinds::default();
        lambda_call_shapes::seed_fixed_input_bindings(shape, &mut known);
        let solutions = self.refine_postponed_function_arguments(
            PostponedRefinementSite {
                scope,
                call_name: name,
                call_label: Some(name),
                arguments: &args,
                selected_shape: shape,
                known_signature: None,
                parameter_by_argument: None,
            },
            arg_tys,
            &mut known,
            aggregate,
        );
        if solutions.is_empty() {
            return;
        }
        let variable_solutions = self.postponed_call_variable_solutions(call, &solutions);
        for (index, argument_ty) in arg_tys.iter_mut().enumerate() {
            let solved =
                crate::types::ty_subst_keep_unbound_closed(*argument_ty, &variable_solutions);
            if solved != *argument_ty && matches!(self.file.expr(args[index]), Expr::Lambda { .. })
            {
                self.set(args[index], solved);
            }
            *argument_ty = solved;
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
}
