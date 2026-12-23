//! A collection literal while the `CollectionLiterals` feature is off.
//!
//! Outside an annotation `[…]` is then an array literal, which kotlinc rejects, and the feature
//! that would give it another meaning is not enabled: both facts are reported on the literal.

use super::{ExpressionKind, ExpressionSubject, Position, Reporter};
use crate::diag::names;

pub(super) fn check(expression: &ExpressionSubject, reporter: &mut Reporter<'_>) {
    let ExpressionKind::CollectionLiteral {
        feature_unsupported: Some(feature_message),
    } = &expression.kind
    else {
        return;
    };
    reporter.report(
        &expression.spans,
        names::UNSUPPORTED_ARRAY_LITERAL_OUTSIDE_OF_ANNOTATION_ERROR,
        Position::Whole,
        "Array literals outside of annotations are unsupported.",
    );
    reporter.report(
        &expression.spans,
        names::UNSUPPORTED_FEATURE,
        Position::Whole,
        feature_message.clone(),
    );
}
