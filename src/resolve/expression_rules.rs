//! The `Checker`'s side of the expression checkers: it builds the subject of a finalized
//! expression from resolved facts and runs the registry's expression checks on it.

use super::checkers::{self, ExpressionKind, ExpressionSubject, Reporter, SourceSpans};
use super::{Checker, ExprId};

impl Checker<'_> {
    /// Run the registry's expression checks on `expression`, once it is finalized.
    pub(super) fn check_expression_rules(&mut self, expression: ExprId) {
        if self.discover_anonymous_captures {
            return;
        }
        let Some(kind) = self.expression_kind(expression) else {
            return;
        };
        let subject = ExpressionSubject {
            spans: SourceSpans {
                default: self.span(expression),
                modifiers: Vec::new(),
                annotations: Vec::new(),
            },
            kind,
        };
        let mut reporter = Reporter::new(
            self.diags,
            self.file.language.reference,
            &self.active_lexical_policies,
        );
        checkers::check_expression(self.compilation_target, &subject, &mut reporter);
    }

    /// The facts of `expression` the registry has a check for, or `None` when it has none.
    fn expression_kind(&self, expression: ExprId) -> Option<ExpressionKind> {
        if self.file.collection_literal_calls.contains(&expression.0) {
            return Some(ExpressionKind::CollectionLiteral {
                feature_unsupported: self
                    .file
                    .language
                    .unsupported_collection_literals
                    .as_ref()
                    .map(|report| report.message.clone()),
            });
        }
        None
    }
}
