//! A lambda body spliced into its caller is numbered like kotlinc's standalone lambda method: its
//! temporaries fold away and the slots they held close before the splice, even when code after the
//! splice reuses that slot. `require(c) { }` inside `let` stores its condition in a temporary that
//! folds away; the message lambda's `$i$a` marker takes the slot the temporary held, and the
//! later `map` takes the same slot again.
use super::common;

const SOURCE: &str = include_str!("box_regressions/InlinedLambdaSlotsBeforeLaterReuse.kt");

#[test]
fn a_spliced_lambda_closes_the_slots_of_its_folded_temporaries_before_later_code_reuses_them() {
    common::assert_class_code_matches_kotlinc(
        "InlinedLambdaSlotsBeforeLaterReuse",
        SOURCE,
        "InlinedLambdaSlotsBeforeLaterReuseKt",
    );
}
