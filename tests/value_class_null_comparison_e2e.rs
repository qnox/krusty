//! Nullable value-class reads compared directly against `null` skip `unbox-impl`.
//!
//! When a nullable value class with a reference carrier (`Str?` from `Box<Str?>.boxed` or
//! `List<Str?>[0]`) is only compared against `null` (`==`, `!=`), kotlinc checks
//! the erased reference directly with `ifnull`/`ifnonnull`. Safe calls and safe casts still
//! materialize their null-safe unbox.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassNullComparison.kt");

/// Direct null comparisons check the erased slot reference; safe calls and safe casts keep unboxing.
#[test]
fn nullable_value_class_null_comparisons_match_kotlinc() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    common::assert_class_matches_kotlinc(
        "ValueClassNullComparison",
        &source,
        "ValueClassNullComparisonKt",
    );
    common::expect_box_same_as_kotlinc(&source, "ValueClassNullComparisonRun");
}
