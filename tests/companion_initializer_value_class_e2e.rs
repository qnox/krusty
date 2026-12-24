//! A companion initializer that the outer class's `<clinit>` runs constructs value classes through
//! their `constructor-impl`, against kotlinc.
//!
//! With an `init` block the whole companion initializer moves to the outer `<clinit>`, keeping its
//! source order. The value-class rewrite visited the companion's initializer only while the
//! companion still owned it, so the moved body kept `new Id(0)` and stored the box where the field
//! holds the carrier: a `VerifyError`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/movedInitializerRuns.kt");

#[test]
fn moved_initializer_constructs_the_carrier() {
    common::assert_classes_identical_to_kotlinc(
        "CompanionInitializerValueClass",
        &common::portable_sources::for_jvm(SOURCE),
        &["Holder"],
    );
}
