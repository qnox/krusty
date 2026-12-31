//! Kotlin's conversions of an already-materialized function value to another function type.
//!
//! A value of a regular function type converts to a `suspend` function type of the same shape
//! (suspend conversion), and under `+UnitConversionsOnArbitraryExpressions` a value whose result is
//! not `Unit` converts to the same shape returning `Unit` (unit conversion). The two compose, and a
//! value that is already `suspend` unit-converts to a `suspend` target. The resolver selects the
//! exact callable constituent the conversion wraps; checked FIR carries the pair and common
//! lowering realizes it without selecting again.
//!
//! A function value's applicability to a function-typed parameter lives here too, because the
//! argument boundary is where unit conversion may apply to the value's own result.
//!
//! kotlinc converts a value only where it is passed as a call argument (positional, named, or a
//! conditional passed as one). An initializer, assignment, return, expression body or lambda
//! result of a regular function type is a type mismatch against a `suspend` or `Unit`-returning
//! target, so only the argument seams consult the conversion.

use crate::ast::{Expr, ExprId};
use crate::fx_hash::HashMap;
use crate::symbol_resolver::CallArgKind;
use crate::types::{FnSig, Ty, TyKind};

use super::{Checker, CheckerScope, ExprLowering, ResolvedSamConversion};

/// The function-value conversion a value takes before a functional interface wraps it: kotlinc
/// converts `value` to the interface method's function type first, so what the interface wraps is
/// the converted value.
#[derive(Clone, Copy, Debug)]
pub struct SamOperandConversion {
    pub from: Ty,
    pub to: Ty,
    pub keeps_null: bool,
}

impl Checker<'_> {
    pub(super) fn sam_argument_allows_unit_coercion(&self, argument: ExprId) -> bool {
        matches!(
            self.file.expr(argument),
            Expr::Lambda { .. } | Expr::CallableRef { .. }
        ) || self.file.language.unit_conversions_on_arbitrary_expressions
    }

    pub(super) fn function_argument_kind(
        &self,
        argument: ExprId,
        nominal: Ty,
        function: Ty,
    ) -> Option<CallArgKind> {
        let allows_unit_coercion = self.sam_argument_allows_unit_coercion(argument);
        (function != nominal
            || (allows_unit_coercion && !matches!(self.file.expr(argument), Expr::Lambda { .. })))
        .then_some(CallArgKind::FunctionValue {
            nominal,
            function,
            allows_unit_coercion,
        })
    }

    /// [`Checker::expression_type_for_expected`] at a call-argument boundary, where a function
    /// value also reaches `expected` through a function-value conversion.
    pub(super) fn argument_type_for_expected(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Ty {
        self.function_value_conversion_source(scope, argument, nominal, expected)
            .unwrap_or_else(|| {
                self.expression_type_for_expected(scope, argument, nominal, expected)
            })
    }

    /// Whether a `null` function value of the declared type `nominal` stays `null` through a
    /// function-value conversion. A type parameter with a nullable function bound and any other
    /// nullable function type each have a release range that converts it to an adapter instead
    /// ([`crate::kotlin_version::Quirk::NullTypeParameterFunctionValueIsDereferenced`],
    /// [`crate::kotlin_version::Quirk::NullFunctionValueConvertsToAdapter`]).
    fn null_function_value_stays(&self, nominal: Ty) -> bool {
        let converts = if nominal.is_ty_param() {
            crate::kotlin_version::Quirk::NullTypeParameterFunctionValueIsDereferenced
        } else {
            crate::kotlin_version::Quirk::NullFunctionValueConvertsToAdapter
        };
        !self.file.language.reference.has(converts)
    }

    /// Commit the type of a selected call's argument. Reaching this seam means the call has
    /// committed its parameter type, so the exact callable constituent a function-value conversion
    /// wraps is retained for checked FIR. A callable reference carries its own checked adaptation
    /// and never acquires a second wrapper.
    pub(super) fn recorded_argument_type_for_expected(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Ty {
        self.selected_function_value_conversions.remove(&argument);
        match self.function_value_conversion_source(scope, argument, nominal, expected) {
            Some(source) => {
                if !matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
                    let keeps_null =
                        source.admits_null() && self.null_function_value_stays(nominal);
                    self.selected_function_value_conversions
                        .insert(argument, (source, expected, keeps_null));
                }
                source
            }
            None => self.recorded_expression_type_for_expected(scope, argument, nominal, expected),
        }
    }

    /// The conversion `argument`, of type `nominal`, takes before `sam` wraps it. A literal or a
    /// callable reference takes the method's shape where it is checked, so neither is converted.
    pub(super) fn sam_operand_conversion(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        nominal: Ty,
        sam: &crate::symbol_resolver::SamSignature,
    ) -> Option<SamOperandConversion> {
        if matches!(
            self.file.expr(argument),
            Expr::Lambda { .. } | Expr::CallableRef { .. }
        ) {
            return None;
        }
        let method = sam.argument_function_shape();
        let expected = if nominal.admits_null() {
            Ty::nullable(method)
        } else {
            method
        };
        let from = self.function_value_conversion_source(scope, argument, nominal, expected)?;
        let keeps_null = from.admits_null();
        Some(SamOperandConversion {
            from,
            to: if keeps_null { expected } else { method },
            keeps_null,
        })
    }

    /// Whether a function type returning `expected` admits a value whose result is not `Unit`
    /// through unit conversion.
    pub(super) fn unit_conversion_admits_result(&self, expected: Ty) -> bool {
        self.file.language.unit_conversions_on_arbitrary_expressions && expected == Ty::Unit
    }

    /// Whether the function value `actual` fits a function-typed parameter `expected` whose
    /// signature may have reached the checker erased: a classpath `(StringBuilder) -> Unit` is a bare
    /// `Function1`, `(Any) -> Any`, and a source `() -> T` erases the same way. The two match on
    /// arity and suspend-ness; parameters are accepted contravariantly and the result covariantly,
    /// and a component that is the erased top or mentions a type parameter is left to inference.
    pub(super) fn erased_function_param_fits(
        &self,
        scope: Option<&CheckerScope<'_>>,
        expected: Ty,
        actual: Ty,
    ) -> bool {
        self.function_shape_fits(scope, expected, actual, true)
    }

    /// [`Self::erased_function_param_fits`] for a generic constructor's function-typed parameter,
    /// where either side may be nullable.
    pub(super) fn generic_function_constructor_arg_fits(
        &self,
        scope: Option<&CheckerScope<'_>>,
        expected: Ty,
        actual: Ty,
    ) -> bool {
        if actual == Ty::Null {
            return expected.is_nullable();
        }
        if actual.is_nullable() && !expected.is_nullable() {
            return false;
        }
        self.erased_function_param_fits(scope, expected.non_null(), actual.non_null())
    }

    /// The shape comparison. Unit conversion of the value's own result applies only `at_argument`:
    /// it is an argument-boundary conversion, so a function type nested in a parameter or result
    /// compares by subtyping alone (`(() -> Unit) -> Unit` does not reach `(() -> String) -> Unit`).
    fn function_shape_fits(
        &self,
        scope: Option<&CheckerScope<'_>>,
        expected: Ty,
        actual: Ty,
        at_argument: bool,
    ) -> bool {
        let (TyKind::Fun(expected), TyKind::Fun(actual)) = (expected.kind(), actual.kind()) else {
            return false;
        };
        // Function types of different kinds are unrelated.
        expected.kind == actual.kind
            && expected.params.len() == actual.params.len()
            // Suspend conversion is one-way: a regular function value may be wrapped as suspend;
            // a suspend value cannot flow to a regular function parameter.
            && (!actual.suspend || expected.suspend)
            && expected
                .params
                .iter()
                .zip(&actual.params)
                .all(|(expected, actual)| self.function_component_accepts(scope, *actual, *expected))
            // Lambdas and callable references are normalized before this comparison. A stored
            // `() -> String` value reaches `() -> Unit` only through the language's unit conversion.
            && (self.function_component_accepts(scope, expected.ret, actual.ret)
                || at_argument && self.unit_conversion_admits_result(expected.ret))
    }

    /// Whether one component of a function type, `supertype`, accepts `subtype`. A component typed
    /// by the `null` literal is `Nothing?`. A nested function type compares by shape again, so its own
    /// erased or generic components stay open to inference.
    fn function_component_accepts(
        &self,
        scope: Option<&CheckerScope<'_>>,
        supertype: Ty,
        subtype: Ty,
    ) -> bool {
        let supertype = if supertype == Ty::Null {
            Ty::nullable(Ty::Nothing)
        } else {
            supertype
        };
        if supertype == subtype
            || supertype.is_erased_top()
            || supertype == Ty::Error
            || subtype == Ty::Error
            || supertype.mentions_pending()
            || subtype.mentions_pending()
            || self.postponed_call_mentions(supertype)
            || self.postponed_call_mentions(subtype)
            || !self.component_types_are_fixed(scope, supertype, subtype)
        {
            return true;
        }
        if subtype == Ty::Null {
            return supertype.is_nullable();
        }
        crate::assignable::is_assignable(&crate::assignable::TyCtx::new(), self, subtype, supertype)
            || (!subtype.is_nullable() || supertype.is_nullable())
                && self.function_shape_fits(scope, supertype.non_null(), subtype.non_null(), false)
    }

    /// Whether a function-type component pair is judged by subtyping. A component free of type
    /// parameters is. One that mentions a parameter is judged only when `scope` shows an enclosing
    /// declaration fixes every parameter either side mentions: such a parameter is a real type
    /// (`(ConfigBox<T>) -> String` is no `(ConfigBox<Int>) -> String`), whereas the callee's own
    /// variables stay with inference.
    fn component_types_are_fixed(
        &self,
        scope: Option<&CheckerScope<'_>>,
        supertype: Ty,
        subtype: Ty,
    ) -> bool {
        let mentions_parameter = supertype.mentions_ty_param() || subtype.mentions_ty_param();
        !mentions_parameter
            || scope.is_some_and(|scope| {
                Self::type_is_lexically_fixed(scope, supertype)
                    && Self::type_is_lexically_fixed(scope, subtype)
            })
    }

    /// Whether the function value `argument` is inapplicable to a function-typed parameter. The
    /// assignability report compares function types by arity alone, so an inapplicable candidate's
    /// diagnostic consults the applicability relation, including any function-value conversion. A
    /// callable reference is not a value here: its own adaptation owns its diagnostics.
    pub(super) fn function_value_rejected(
        &self,
        scope: Option<&CheckerScope<'_>>,
        argument: ExprId,
        expected: Ty,
        actual: Ty,
    ) -> bool {
        !matches!(self.file.expr(argument), Expr::CallableRef { .. })
            && expected.non_null().is_fun()
            && actual.non_null().is_fun()
            && self
                .member_argument_score(scope, expected, actual)
                .is_none()
    }

    /// The type a rejected function value is reported as: suspend conversion applies before the
    /// rest of the value's shape is compared, so a regular value reaching a suspend parameter is
    /// reported as the suspend function it converted to.
    pub(super) fn suspend_converted_argument(&self, expected: Ty, actual: Ty) -> Ty {
        match (expected.non_null().kind(), actual.kind()) {
            (TyKind::Fun(target), TyKind::Fun(source)) if target.suspend && !source.suspend => {
                Ty::fun_with_shape(
                    source.params.clone(),
                    source.ret,
                    source.context_count,
                    source.has_receiver,
                    true,
                )
            }
            _ => actual,
        }
    }

    /// Select the exact callable constituent of `expression` that a function-value conversion
    /// wraps for `expected`. As in kotlinc, kind conversion applies first and unit conversion then
    /// compares the rest, so an already-suspend constituent is kept for a suspend target and only
    /// its result converts. The nominal value can implement several function supertypes; arity
    /// alone is not enough, so each complete function type is compared against the target with the
    /// converted components (suspension, a non-`Unit` result) taken from the candidate. `None`
    /// when the value needs no conversion or none applies.
    fn function_value_conversion_source(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Option<Ty> {
        let TyKind::Fun(target) = expected.non_null().kind() else {
            return None;
        };
        // A callable reference adapts its own result to `Unit` as part of its checked reference
        // adaptation; it is not a value converted after the fact.
        let unit_conversion = self.unit_conversion_admits_result(target.ret)
            && !matches!(self.file.expr(expression), Expr::CallableRef { .. });
        if !target.suspend && !unit_conversion {
            return None;
        }
        self.expression_function_types(scope, expression, nominal)
            .into_iter()
            .find(|candidate| {
                let TyKind::Fun(source) = candidate.non_null().kind() else {
                    return false;
                };
                // Kind conversion only adds suspension: a suspend value never reaches a regular
                // function type. An already-suspend value keeps its kind for a suspend target.
                if source.suspend && !target.suspend {
                    return false;
                }
                let converts_result =
                    unit_conversion && !self.receiver_is_assignable(source.ret, Ty::Unit);
                if source.suspend == target.suspend && !converts_result {
                    return false;
                }
                // A nullable value converts only where the target admits `null` too.
                let converted_target = expected.rewrap_nullability(
                    Ty::fun_with_shape(
                        target.params.clone(),
                        if converts_result {
                            source.ret
                        } else {
                            target.ret
                        },
                        target.context_count,
                        target.has_receiver,
                        source.suspend,
                    )
                    .with_function_kind(target.kind),
                );
                self.receiver_is_assignable(*candidate, converted_target)
            })
            .map(|candidate| {
                // A type parameter whose bound admits `null` can hold `null`, which the converted
                // value then stays, in the releases that do not convert it as if it were present.
                if nominal.upper_bound_admits_null()
                    && !candidate.admits_null()
                    && self.null_function_value_stays(nominal)
                {
                    Ty::nullable(candidate)
                } else {
                    candidate
                }
            })
    }

    /// Whether a function value of type `actual` is rejected where `expected` is required at a
    /// `context` boundary: its parameters (contravariant) or result (covariant) do not fit, or it
    /// reaches `expected` only through a conversion that boundary does not admit. `(Int) -> Int?`
    /// is not a `(String) -> String?`. A type that still names an unsolved variable, a type
    /// parameter, or an error is decided where it is solved, and a call argument is related where
    /// the call is resolved, against the formals it solves.
    pub(super) fn function_value_is_rejected(
        &self,
        context: &str,
        expected: Ty,
        actual: Ty,
        expected_sig: &FnSig,
        actual_sig: &FnSig,
    ) -> bool {
        let settled = |ty: Ty| {
            !ty.mentions_ty_param()
                && !ty.mentions_type_variable()
                && !ty.mentions_pending()
                && !ty.mentions_error()
        };
        // A result is coerced to `Unit` where `Unit` is expected: the operand's own result is then
        // no part of the relation (`function_value_needs_conversion` decides where that coercion
        // is not allowed).
        let related = if expected_sig.ret == Ty::Unit {
            actual_sig.with_components(actual_sig.params.to_vec(), expected_sig.ret)
        } else {
            actual
        };
        let mismatched = !is_call_argument_context(context)
            && settled(expected)
            && settled(actual)
            && !crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                self,
                related,
                expected,
            );
        // No conversion changes a function type's kind, at a call argument either.
        expected_sig.kind != actual_sig.kind
            || mismatched
            || self.function_value_needs_conversion(context, expected_sig, actual_sig)
    }

    /// Whether a function value of shape `actual` reaches `expected` at a `context` boundary only
    /// through a function-value conversion, which only a call argument admits: a regular value
    /// where a `suspend` function is expected (or the reverse, which never converts), or a value
    /// with a concrete non-`Unit` result where the target returns `Unit`.
    pub(super) fn function_value_needs_conversion(
        &self,
        context: &str,
        expected: &FnSig,
        actual: &FnSig,
    ) -> bool {
        if is_call_argument_context(context) {
            return false;
        }
        let converts_result = expected.ret == Ty::Unit
            && !matches!(actual.ret, Ty::Unit | Ty::Nothing | Ty::Pending | Ty::Error)
            && !actual.ret.is_erased_top()
            && !actual.ret.mentions_ty_param()
            && !actual.ret.mentions_pending();
        expected.suspend != actual.suspend || converts_result
    }
}

/// Whether a value is checked as a call argument, which is related where the call is resolved.
fn is_call_argument_context(context: &str) -> bool {
    matches!(context, "argument" | "generic argument")
}

/// The arguments a functional interface wraps only after their function value is converted, both
/// the ones a call converts and the ones a SAM constructor does.
pub(super) fn converted_sam_operands<'a>(
    conversions: &'a HashMap<ExprId, ResolvedSamConversion>,
    lowerings: &'a HashMap<ExprId, ExprLowering>,
) -> impl Iterator<Item = ExprId> + 'a {
    conversions
        .iter()
        .filter(|(_, conversion)| conversion.operand.is_some())
        .map(|(argument, _)| *argument)
        .chain(lowerings.values().filter_map(|lowering| match lowering {
            ExprLowering::SamConstructor {
                operand: Some((argument, _)),
                ..
            } => Some(*argument),
            _ => None,
        }))
}
