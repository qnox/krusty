//! Reshaping a selected call's lambda arguments, and retiring the probe that preceded it.
//!
//! A call's arguments must be typed before a candidate can be chosen, so a lambda is first judged
//! with no expected shape: a receiver lambda has no receiver to resolve against and reports
//! unresolved references for members that are perfectly real. Those diagnostics are held aside, the
//! probe's account of them is dropped, and the shared selected-argument commit rechecks the lambdas
//! against the parameters the selected callable declares.
//!
use super::*;

impl Checker<'_> {
    /// Type the arguments of a receiver-less qualified call (`package.name(args)`, or a
    /// classifier's associated function) before it selects, returning the mark from which
    /// [`Checker::retire_selected_lambda_probe`] drops what the selected commit supersedes.
    ///
    /// A sole declaration shapes its lambdas from its parameters and the call's expected result:
    /// judged with no shape, the last expression of `p.mine { listOf(1) }` would ignore the
    /// `List<Long>` the call owes. That check is the one the commit keeps, so its diagnostics
    /// stay in the sink. An overload family is judged with no shape, because the lambda's own
    /// result or written parameter types may be what picks the declaration, and those
    /// diagnostics are held aside.
    pub(super) fn probe_function_family_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, name, args): (ExprId, &str, &[ExprId]),
        (candidates, type_args): (&[crate::libraries::FunctionInfo], &[Ty]),
        expected: Option<Ty>,
    ) -> (Vec<Ty>, usize) {
        let probe_mark = self.diags.diags.len();
        let [sole] = candidates else {
            let arg_tys = self.arg_tys(scope, args);
            self.postponed_diagnostics
                .capture_since(call, self.diags, probe_mark);
            return (arg_tys, probe_mark);
        };
        let family = ProviderMemberFamily {
            result_constraint: CallResultConstraint::direct(expected),
            receiver: None,
            members: vec![sole.clone()],
        };
        let kinds =
            self.provider_member_lambda_arg_kinds(scope, call, family, name, args, type_args);
        let shaped_mark = self.diags.diags.len();
        let arg_tys = kinds
            .iter()
            .zip(args)
            .map(|(kind, &argument)| {
                // A lambda the declaration cannot take gets no shape from it. It is typed as
                // written, so the inapplicable call is reported against what it is.
                if kind.ty() == Ty::Error && matches!(self.file.expr(argument), Expr::Lambda { .. })
                {
                    self.expr(scope, argument)
                } else {
                    kind.ty()
                }
            })
            .collect();
        self.postponed_diagnostics
            .capture_since(call, self.diags, shaped_mark);
        (arg_tys, shaped_mark)
    }

    /// Retire exactly the lambda diagnostics from a successful argument probe.
    ///
    /// [`Checker::finish_top_level_call`] commits every source argument through the shared selected
    /// argument mapper immediately after this operation. That owner applies named/default/vararg and
    /// context mapping together with the selected generic substitution; duplicating any of that here
    /// makes qualified spelling a second overload/argument path.
    pub(super) fn retire_selected_lambda_probe(
        &mut self,
        call: ExprId,
        args: &[ExprId],
        probe_mark: usize,
    ) {
        // The probe's LAMBDA diagnostics described a body with no shape; selected-argument commit
        // supersedes them. Everything else in the batch — an ordinary argument that does not resolve,
        // for instance — is authoritative and must still reach the user, so only the lambda spans are
        // dropped and the rest returns to the sink in source order. Dropping the whole batch lets a
        // call select through `Ty::Error` and report nothing at all.
        let lambda_spans: Vec<crate::diag::Span> = args
            .iter()
            .filter(|&&argument| matches!(self.file.expr(argument), Expr::Lambda { .. }))
            .map(|&argument| self.span(argument))
            .collect();
        self.postponed_diagnostics
            .discard_within(call, self.diags, probe_mark, &lambda_spans);
    }

    /// Type a member call's ordinary argument before its parameter is known. A lambda written
    /// inside that argument (`put("a" to { it.clear() })`) is judged with no expected shape, so
    /// its diagnostics are held aside: the selected-argument commit retypes the argument against
    /// the parameter, which discards them, and a probe nothing retypes reports them when the
    /// statement completes.
    pub(super) fn probe_call_argument_holding_lambda_diagnostics(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
    ) -> Option<Ty> {
        let holds_lambda = self.contains_lambda_below(argument);
        let mark = self.diags.diags.len();
        let probed = self.check_call_argument_or_postpone_context_sensitive_name(scope, argument);
        if holds_lambda {
            self.postponed_diagnostics
                .capture_since(argument, self.diags, mark);
        }
        probed
    }

    fn contains_lambda_below(&self, root: ExprId) -> bool {
        let mut pending = vec![root];
        while let Some(expression) = pending.pop() {
            if expression != root && matches!(self.file.expr(expression), Expr::Lambda { .. }) {
                return true;
            }
            self.file.any_child_expr(
                expression,
                &mut |child| {
                    pending.push(child);
                    false
                },
                &mut |_| false,
            );
        }
        false
    }

    /// Select a constructor for `Outer.Nested(args)`. A lambda among the arguments takes its
    /// shape from the classifier's constructors, as a qualified function call's does.
    pub(super) fn record_nested_library_constructor(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, name, args): (ExprId, &str, &[ExprId]),
        internal: TypeName,
        options: LibraryConstructorOptions<'_>,
    ) -> Result<LibraryConstructorSelection, LibraryConstructorFailure> {
        let probe_mark = args
            .iter()
            .any(|&argument| matches!(self.file.expr(argument), Expr::Lambda { .. }))
            .then(|| {
                let candidates = self.scope_constructor_candidates(scope, internal, call);
                let type_args = self.explicit_call_type_args(scope, call);
                self.probe_function_family_arguments(
                    scope,
                    (call, name, args),
                    (&candidates, &type_args),
                    options.expected,
                )
                .1
            });
        let selection =
            self.record_resolved_library_constructor(scope, call, internal, args, options);
        if let (Ok(LibraryConstructorSelection::Selected), Some(probe_mark)) =
            (&selection, probe_mark)
        {
            self.retire_selected_lambda_probe(call, args, probe_mark);
        }
        selection
    }
}
