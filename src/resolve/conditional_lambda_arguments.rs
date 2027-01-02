//! A conditional argument that yields function literals.
//!
//! `if`, `when`, `try` and `?:` hand their branches' values to the parameter, so a lambda written
//! there takes its receiver and inputs from that parameter, like a lambda written as the argument
//! itself. Checking such an argument therefore waits for the parameter.

use super::*;
use crate::libraries::GenericSig;

impl Checker<'_> {
    /// Whether `argument` is a conditional, rather than a lambda itself, that yields lambdas.
    pub(super) fn conditional_yields_lambda(&self, argument: ExprId) -> bool {
        !matches!(self.file.expr(argument), Expr::Lambda { .. })
            && self.file.yields_lambda_literal(argument)
    }

    /// Whether `argument` is checked before `parameter` can be its expected type, because
    /// `parameter` still mentions a callee formal that no argument has bound (or that was bound
    /// only by a projected expectation while another parameter also constrains it). A
    /// conditional's lambdas still take their inputs from a parameter whose open formals only reach
    /// its result.
    pub(super) fn argument_precedes_open_parameter(
        &self,
        argument: ExprId,
        parameter: Ty,
        generic: Option<&GenericSig>,
        parameter_index: usize,
        packed_vararg: bool,
        bindings: &crate::symbol_resolver::GSigBinds,
        projected_result_formals: &crate::fx_hash::HashSet<crate::types::TyParamName>,
    ) -> bool {
        let Some(generic) = generic else {
            return false;
        };
        let declared = generic
            .params
            .get(parameter_index)
            .copied()
            .map(|declared| {
                if packed_vararg {
                    declared.array_read_elem().unwrap_or(Ty::Error)
                } else {
                    declared
                }
            });
        let is_open_for_parameter = |formal: &crate::types::TyParamName| {
            !bindings.contains_key(formal.as_str())
                || (projected_result_formals.contains(formal)
                    && generic.params.iter().enumerate().any(|(other, &param)| {
                        other != parameter_index
                            && ty_mentions_param(param, std::slice::from_ref(formal))
                    }))
        };
        let mentions_open = |ty: Ty| {
            generic.formals.iter().any(|formal| {
                !bindings.contains_key(formal.as_str())
                    && ty_mentions_param(ty, std::slice::from_ref(formal))
            })
        };
        let has_open_callee_formal = declared.is_some_and(|declared| {
            generic.formals.iter().any(|formal| {
                is_open_for_parameter(formal)
                    && ty_mentions_param(declared, std::slice::from_ref(formal))
            })
        });
        if !has_open_callee_formal && !mentions_open(parameter) {
            return false;
        }
        let shapes_inputs = self.file.yields_lambda_literal(argument)
            && parameter
                .non_null()
                .fun_params()
                .is_some_and(|inputs| !inputs.iter().any(|&input| mentions_open(input)));
        !shapes_inputs
    }

    /// Whether `argument` was left unchecked for `expected` and is committed against it now.
    pub(super) fn conditional_lambda_awaits_selection(&self, argument: ExprId, actual: Ty) -> bool {
        actual == Ty::Error && self.conditional_yields_lambda(argument)
    }

    /// Whether a lambda the argument yields can be a value of `parameter` at all: `parameter` is a
    /// function type, a functional interface, or a supertype of functions such as `Any`.
    pub(super) fn parameter_admits_function_value(&self, parameter: Ty) -> bool {
        parameter.non_null().is_fun()
            || self.semantic_sam_signature(parameter).is_some()
            || self.receiver_is_assignable(Ty::fun(Vec::new(), Ty::Unit), parameter)
    }

    /// The argument types a call offers its candidates before one is selected: `None` for an
    /// argument its parameter has to shape. A call without any functional argument needs no such
    /// pre-check.
    pub(super) fn argument_evidence_before_selection(
        &mut self,
        scope: &CheckerScope<'_>,
        args: &[ExprId],
    ) -> Option<Vec<Option<Ty>>> {
        let functional = args.iter().any(|&argument| {
            matches!(self.file.expr(argument), Expr::CallableRef { .. })
                || self.file.yields_lambda_literal(argument)
                || self.is_local_function_value(scope, argument)
        });
        functional.then(|| {
            args.iter()
                .map(|&argument| {
                    if matches!(self.file.expr(argument), Expr::CallableRef { .. })
                        || self.file.yields_lambda_literal(argument)
                    {
                        None
                    } else {
                        self.check_call_argument_or_postpone_context_sensitive_name(scope, argument)
                    }
                })
                .collect()
        })
    }

    /// Whether `argument` names a local value of a function type.
    pub(super) fn is_local_function_value(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
    ) -> bool {
        matches!(self.file.expr(argument), Expr::Name(name)
            if self.local_callable_type(scope, name).is_some())
    }
}
