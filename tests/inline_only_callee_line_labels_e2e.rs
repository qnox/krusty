//! kotlinc drops an `@InlineOnly` body's line numbers in `prepareNode`, before the body's
//! temporaries are folded (`preprocessNodeBeforeInline`), so no line label stands between a store
//! and its loads when the fold looks at them. A nested `firstNotNullOfOrNull` and a `runCatching`
//! result folded through `Result.fold` take their local slots from that fold alone.
use super::common;

const FIRST_NOT_NULL: &str = include_str!("box_regressions/InlineOnlyLineLabels.kt");
const FOLD: &str = include_str!("box_regressions/InlineOnlyFoldAfterRunCatching.kt");

#[test]
fn an_inline_only_body_folds_its_temporaries_without_its_line_numbers() {
    common::assert_class_code_matches_kotlinc(
        "InlineOnlyLineLabels",
        FIRST_NOT_NULL,
        "InlineOnlyLineLabelsKt",
    );
}

#[test]
fn a_result_fold_after_run_catching_keeps_no_slot_for_its_exception_temporary() {
    common::assert_class_code_matches_kotlinc(
        "InlineOnlyFoldAfterRunCatching",
        FOLD,
        "InlineOnlyFoldAfterRunCatchingKt",
    );
}
