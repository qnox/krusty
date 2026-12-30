//! Where a call's argument-mapping errors point, for every construct that maps arguments.

use super::*;

/// The source positions the mapping errors of one argument list are reported at. A call
/// expression and a constructor delegation (`this(...)`, `super(...)`) write them differently; the
/// errors and their wording are the same.
pub(super) struct ArgumentMappingSite {
    /// The callee's name, or the `this`/`super` keyword.
    pub(super) callee_name: Span,
    /// An error about the argument list as a whole, with no argument of its own, points here.
    pub(super) argument_list: Span,
    /// Each argument's `name =` label, parallel to the arguments; shorter when none is recorded.
    pub(super) argument_names: Vec<Option<Span>>,
}

impl Checker<'_> {
    /// The positions of a call expression's argument list.
    pub(super) fn call_mapping_site(&self, call: ExprId, args: &[ExprId]) -> ArgumentMappingSite {
        ArgumentMappingSite {
            callee_name: self.call_callee_name_span(call),
            argument_list: self.call_argument_list_span(call, args),
            argument_names: (0..args.len())
                .map(|argument| self.call_argument_name_span(call, argument))
                .collect(),
        }
    }

    /// Report one argument list's mapping errors in source order; where they share a position, in
    /// the order mapping found them, as kotlinc lists them.
    pub(super) fn report_argument_mapping_errors(
        &mut self,
        site: &ArgumentMappingSite,
        args: &[ExprId],
        failure: CallArgMappingFailure,
        finding: impl Fn(&CallArgMappingError) -> crate::diag::Finding,
    ) {
        let reported_from = self.diags.diags.len();
        for error in failure.errors {
            let mut finding = finding(&error);
            if let CallArgMappingError::TooManyArguments { argument, .. } = &error {
                if self.is_lambda_on_new_line(args.get(*argument).copied()) {
                    finding = crate::diagnostic_wording::unexpected_trailing_lambda_on_a_new_line()
                        .into();
                }
            }
            let compiler_span = match &error {
                CallArgMappingError::NoParameterNamed { argument, .. }
                | CallArgMappingError::NamedArgumentNotAllowed { argument }
                | CallArgMappingError::AlreadyPassed { argument } => site
                    .argument_names
                    .get(*argument)
                    .copied()
                    .flatten()
                    .unwrap_or(site.argument_list),
                CallArgMappingError::PositionalAfterNamed { argument }
                | CallArgMappingError::TooManyArguments { argument, .. }
                | CallArgMappingError::TrailingLambdaOnVararg { argument } => args
                    .get(*argument)
                    .map(|argument| self.span(*argument))
                    .unwrap_or(site.argument_list),
                CallArgMappingError::MissingRequired { .. } => site.callee_name,
            };
            if error.highlights_callee() {
                self.diags
                    .error_with_editor_span(compiler_span, site.callee_name, finding);
            } else {
                self.diags.report_finding(compiler_span, finding);
            }
        }
        self.diags.sort_source_order_from(reported_from);
    }

    /// Where an argument-count error with no argument of its own points: the first surplus
    /// argument, else the argument list.
    pub(super) fn arity_error_span(
        &self,
        site: &ArgumentMappingSite,
        args: &[ExprId],
        expected: usize,
    ) -> Span {
        args.get(expected)
            .map_or(site.argument_list, |argument| self.span(*argument))
    }

    /// Whether `argument` is a lambda written on the line after the call it was passed to. When
    /// no parameter takes it, kotlinc reports that rather than too many arguments.
    pub(super) fn is_lambda_on_new_line(&self, argument: Option<ExprId>) -> bool {
        argument.is_some_and(|lambda| self.file.lambdas_on_new_line.contains(&lambda.0))
    }
}
