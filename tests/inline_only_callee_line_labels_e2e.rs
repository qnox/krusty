//! kotlinc folds an inlined body's temporaries before the body's line numbers are dropped
//! (`preprocessNodeBeforeInline`), and `astore t; aload y; aload t` becomes `aload y; swap` only
//! when the three instructions are adjacent. A line number's label standing between the store and
//! the lambda load of `firstNotNullOfOrNull`'s `element` keeps the temporary in the body, so the
//! lambda's parameter and the body's own `result` land one slot higher and share a slot.
use super::common;

const SOURCE: &str = include_str!("box_regressions/InlineOnlyLineLabels.kt");

#[test]
fn a_line_label_between_an_inline_only_bodys_store_and_load_keeps_its_temporary() {
    common::assert_class_code_matches_kotlinc(
        "InlineOnlyLineLabels",
        SOURCE,
        "InlineOnlyLineLabelsKt",
    );
}
