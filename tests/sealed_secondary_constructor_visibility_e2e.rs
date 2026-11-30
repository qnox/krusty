//! A sealed class's secondary constructors are protected unless declared otherwise.
//!
//! kotlinc records the protected visibility of a sealed class's secondary constructor in its
//! `Class.constructor` flags, as it does for the primary one; `private` and `protected` stay as
//! written. krusty recorded the default public visibility.

use super::common;

const SOURCE: &str = include_str!("box_regressions/sealedSecondaryConstructorMetadata.kt");

#[test]
fn sealed_class_secondary_constructors_record_protected_as_kotlinc_does() {
    common::assert_class_matches_kotlinc("SealedSecondaryConstructorVisibility", SOURCE, "Shape");
    common::assert_class_matches_kotlinc("SealedSecondaryConstructorVisibility", SOURCE, "Open");
    common::expect_box_same_as_kotlinc(SOURCE, "SealedSecondaryConstructorVisibilityRun");
}
