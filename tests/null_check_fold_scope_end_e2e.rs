//! A folded null check keeps the end of a scope that stands in front of the jump's target label in
//! front of the `pop` too.
//!
//! `toData(event)?.let { return it }` is a safe call whose inline body leaves the function. kotlinc
//! folds `astore; aload; ifnull` into `dup; ifnull L`, puts the `pop` after `L`, and ends the
//! inlined lambda's locals (`it`, `$i$a$-let…`) at the label in front of `L`, so their range stops
//! at the `areturn`. krusty moved those ends after the `pop`.
use super::common;

const SOURCE: &str = include_str!("box_regressions/NullCheckFoldScopeEnd.kt");

#[test]
fn an_inline_scope_ending_before_a_folded_null_check_target_matches_kotlinc() {
    common::assert_class_code_matches_kotlinc("NullCheckFoldScopeEnd", SOURCE, "Reader");
}
