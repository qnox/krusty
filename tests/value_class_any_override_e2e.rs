//! A value class's source `Any` overrides, against kotlinc.
//!
//! kotlinc realizes `override fun toString()` in a value class as the static `toString-impl` over
//! the carrier, then gives the box a `toString()` calling it. That box method is the override on
//! the box: it stands right after `toString-impl`, at the override's place among the declared
//! members, enters on the override's signature line and returns on its last line. krusty appended
//! it after every declared member, with no line.

use super::common;

const PLACEMENT: &str = include_str!("box_regressions/boxedOverrideRuns.kt");

#[test]
fn boxed_override_follows_its_static_impl() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassAnyOverride",
        &common::portable_sources::for_jvm(PLACEMENT),
        &["Text"],
    );
}

/// What an override lifts out of its body is named after the static `-impl` kotlinc renamed it to
/// first: a lambda in `toString` is `toString_impl$lambda$0`, as one in the interface override
/// `describe` is `describe_impl$lambda$0`. krusty named the interface override's lambda that way
/// but kept the source spelling for the `Any` override, `toString$lambda$0`.
const LIFTED: &str = include_str!("box_regressions/overrideLambdaRuns.kt");

#[test]
fn override_lambda_is_named_after_its_static_impl() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassAnyOverrideLambda",
        &common::portable_sources::for_jvm(LIFTED),
        &["Text"],
    );
}

/// A value class's source `equals` override, against kotlinc.
///
/// kotlinc realizes the override as the static `equals-impl` over the carrier and gives the box an
/// `equals(Object)` calling it. That box method is the override, so its parameter keeps
/// `Any.equals`'s `other: Any?` and is annotated `@Nullable`; krusty annotated it `@NotNull`. The
/// specialized `equals-impl0` compares two carriers through the override, on their boxes:
/// `box-impl(p1).equals(box-impl(p2))`. krusty called `equals-impl(p1, box-impl(p2))`.
const CUSTOM_EQUALS: &str = include_str!("box_regressions/customEqualsRuns.kt");

#[test]
fn custom_equals_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassCustomEquals",
        &common::portable_sources::for_jvm(CUSTOM_EQUALS),
        &["Z", "T"],
    );
}
