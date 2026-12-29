//! A bare call's candidates the site cannot see, held until every later callable level declines.

use super::provider_constructor_selection::InvisibleConstructor;
use super::*;

/// What a bare call's tower found but the site cannot access. Like kotlinc's invisible candidate it
/// does not end the tower: an implicit receiver's function-valued property or a companion `invoke`
/// still owns the call, and the report waits for every later level.
#[derive(Default)]
pub(super) struct DeferredInvisible {
    constructor: Option<Box<InvisibleConstructor>>,
    /// The callee span of a top-level function every candidate of which the site cannot see.
    top_level_function: Option<Span>,
}

impl DeferredInvisible {
    /// Keep the first selected constructor the site cannot see.
    pub(super) fn constructor(&mut self, invisible: Box<InvisibleConstructor>) {
        self.constructor.get_or_insert(invisible);
    }

    pub(super) fn has_constructor(&self) -> bool {
        self.constructor.is_some()
    }

    pub(super) fn top_level_function(&mut self, callee: Span) {
        self.top_level_function = Some(callee);
    }
}

impl Checker<'_> {
    /// Report what the tower deferred, the constructor before the function; false when it found
    /// nothing the site cannot see.
    pub(super) fn report_deferred_invisible(
        &mut self,
        call: ExprId,
        name: &str,
        deferred: DeferredInvisible,
    ) -> bool {
        if let Some(invisible) = deferred.constructor {
            self.report_invisible_constructor(call, &invisible);
            return true;
        }
        let Some(span) = deferred.top_level_function else {
            return false;
        };
        self.report_invisible_reference(
            span,
            format!("cannot access '{name}': it is private in its file"),
        );
        true
    }
}
