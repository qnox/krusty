//! kotlinc's `TemporaryVariablesEliminationTransformer` ends with `removeUnusedLocalVariables`, so
//! the slots an inlined body keeps are numbered without the gaps its folded temporaries left.
//!
//! The splice hands the lambda's locals the next raw index after the body's own, and a body local
//! and a lambda local with the same raw index share a final slot. `firstNotNullOfOrNull` folds the
//! element temporary away; with the gap left in place the lambda parameter landed one raw index
//! higher and no longer shared its slot with the body's `result`.
use super::common;

const SOURCE: &str = include_str!("box_regressions/InlinedBodySlotsAfterFoldedTemporaries.kt");

#[test]
fn an_inlined_body_numbers_its_slots_after_its_folded_temporaries_are_removed() {
    common::assert_class_code_matches_kotlinc(
        "InlineCalleeSlotCompaction",
        SOURCE,
        "InlineCalleeSlotCompactionKt",
    );
}
