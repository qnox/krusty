//! Publication of a selected call's result once the captures its solution left in it are
//! approximated.

use super::*;

impl ResolvedCall {
    /// Approximate solver-local captures in a selected call's result and parameter types at
    /// publication. Results follow declaration variance via `approximate_result`; parameter types
    /// declare inputs like a lambda, so captures among function/SAM parameters read as their upper
    /// bound rather than flipping to lower bounds.
    pub(super) fn approximate_captures(&mut self, approximate_result: &dyn Fn(Ty) -> Ty) {
        let approximate_ret = |ret: &mut Ty| {
            if ret.mentions_capture() {
                *ret = approximate_result(*ret);
            }
        };
        let approximate_params = |params: &mut [Ty]| {
            for parameter in params {
                if parameter.mentions_capture() {
                    *parameter = parameter.approximate_lambda_captures();
                }
            }
        };
        match self {
            Self::Member(member) => {
                approximate_ret(&mut member.ret);
                approximate_ret(&mut member.member.ret);
                approximate_params(&mut member.member.params);
                approximate_params(&mut member.physical_params);
            }
            Self::TopLevel(call) => {
                approximate_ret(&mut call.callable.ret);
                approximate_params(&mut call.callable.params);
            }
            Self::Companion(member) => {
                approximate_ret(&mut member.ret);
                approximate_params(&mut member.params);
            }
            Self::Extension(call) => {
                approximate_ret(&mut call.callable.ret);
                approximate_params(&mut call.params);
                approximate_params(&mut call.callable.params);
            }
            Self::MemberExtension {
                params,
                physical_params,
                ret,
                ..
            } => {
                approximate_ret(ret);
                approximate_params(params);
                approximate_params(physical_params);
            }
            Self::LocalFunction(call) => {
                approximate_ret(&mut call.sig.ret);
                approximate_params(&mut call.sig.params);
            }
        }
    }
}

impl Checker<'_> {
    /// Approximate captures in every selected call's result and parameters at publication so calls,
    /// lambdas, and expression types agree.
    pub(super) fn approximate_selected_call_results(&mut self) {
        let mut calls = std::mem::take(&mut self.resolved_calls);
        let mut operator_calls = std::mem::take(&mut self.resolved_operator_calls);
        let mut stmt_operator_calls = std::mem::take(&mut self.resolved_stmt_operator_calls);
        let mut generic_calls = std::mem::take(&mut self.selected_generic_calls);
        let approximate = |ty: Ty| {
            ty.approximate_result_captures_with(&|classifier, index| {
                crate::assignable::TypeOracle::type_param_variance(&*self, classifier, index)
            })
        };
        for call in calls
            .values_mut()
            .chain(
                operator_calls
                    .values_mut()
                    .map(|operator| &mut *operator.call),
            )
            .chain(
                stmt_operator_calls
                    .values_mut()
                    .map(|operator| &mut *operator.call),
            )
        {
            call.approximate_captures(&approximate);
        }
        for call in generic_calls.values_mut() {
            call.approximate_captures(&approximate);
        }
        self.resolved_calls = calls;
        self.resolved_operator_calls = operator_calls;
        self.resolved_stmt_operator_calls = stmt_operator_calls;
        self.selected_generic_calls = generic_calls;
    }
}

/// A SAM conversion's converted function declares its parameters, so a capture among them reads
/// as its bound; see `Ty::approximate_lambda_captures`.
pub(super) fn approximate_sam_conversions(
    conversions: HashMap<ExprId, ResolvedSamConversion>,
) -> HashMap<ExprId, ResolvedSamConversion> {
    conversions
        .into_iter()
        .map(|(expression, mut conversion)| {
            let signature = &mut conversion.signature;
            for parameter in &mut signature.params {
                *parameter = parameter.approximate_lambda_captures();
            }
            signature.ret = signature.ret.approximate_lambda_captures();
            (expression, conversion)
        })
        .collect()
}

/// The published type of every expression: a lambda or callable reference declares its
/// parameters, so a capture among them reads as its bound, and any other value reads its captures
/// through their projections.
pub(super) fn approximate_expression_types(file: &File, types: Vec<Ty>) -> Vec<Ty> {
    types
        .into_iter()
        .enumerate()
        .map(|(index, ty)| match file.expr(ExprId(index as u32)) {
            Expr::Lambda { .. } | Expr::CallableRef { .. } => ty.approximate_lambda_captures(),
            _ => ty.approximate_captures(),
        })
        .collect()
}

/// A callable reference declares its parameters like a lambda, so a capture among them reads as
/// its bound.
pub(super) fn approximate_reference_types(types: HashMap<ExprId, Ty>) -> HashMap<ExprId, Ty> {
    types
        .into_iter()
        .map(|(expression, ty)| (expression, ty.approximate_lambda_captures()))
        .collect()
}

impl Checker<'_> {
    /// Whether `call` selected a member without type parameters of its own, whose captured result
    /// is its receiver's capture rather than a type variable's solution.
    fn declares_no_type_parameters(&self, call: ExprId) -> bool {
        let signature = match self.resolved_calls.get(&call) {
            Some(ResolvedCall::Member(member)) => member.member.generic_sig.as_ref(),
            Some(ResolvedCall::MemberExtension { generic_sig, .. }) => generic_sig.as_deref(),
            _ => return false,
        };
        signature.is_none_or(|signature| signature.formals.is_empty())
    }

    /// A call completes before its consumer reads it: kotlinc approximates a captured type its
    /// result mentions, so a capture never leaves the call that introduced it. A call written as
    /// another call's argument completes with that call: a member's result without type parameters
    /// of its own keeps its receiver's capture there, so the taking call relates it to the same
    /// receiver or its own type variables. A property read
    /// keeps the capture, which is how two members of one receiver share it. A result checked
    /// against an expectation naming a capture is that capture's to relate: `mc.addAll(
    /// arrayListOf())` solves `arrayListOf`'s variable to the capture. A result that does not fit
    /// its `declared` expectation keeps the capture too, so the mismatch names it as kotlinc does.
    pub(super) fn completed_call_result(
        &mut self,
        e: ExprId,
        t: Ty,
        expected: Option<Ty>,
        declared: bool,
    ) -> Ty {
        if matches!(
            self.file.expr(e),
            Expr::Call { .. } | Expr::SafeCall { args: Some(_), .. }
        ) && t.mentions_capture()
            && !(self.declares_no_type_parameters(e)
                && self.receiver_captures.keep_as_argument(self.file, e))
            && !expected.is_some_and(|expected| expected.mentions_capture())
        {
            let approximated = t.approximate_result_captures_with(&|classifier, index| {
                crate::assignable::TypeOracle::type_param_variance(self, classifier, index)
            });
            // A capture that came in through an argument was solved into this result, and reads
            // through its projection like any other solution.
            if declared
                && !self.receiver_captures.kept_an_argument(self.file, e)
                && expected
                    .is_some_and(|expected| !self.receiver_is_assignable(approximated, expected))
            {
                return t;
            }
            self.set(e, approximated)
        } else {
            t
        }
    }
}
