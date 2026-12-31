//! A private value-class constructor used from another class of the same declaration.
//!
//! A value class's constructor is the static `constructor-impl` over its carrier, as private as the
//! declaration it realizes. The companion, a nested class and an anonymous object are other JVM
//! classes, so they reach it through the box's synthetic `access$constructor-impl`, kotlinc's
//! accessor for any private static member; the class's own code calls it directly. A lambda in the
//! companion is a method of the companion and takes the accessor too, also where its result is
//! boxed around the call. A private secondary constructor is its own `constructor-impl` and is
//! reached the same way.

use super::common;

const SOURCE: &str = include_str!("box_regressions/everyScopeConstructsTheValue.kt");

#[test]
fn the_constructor_is_reached_through_kotlincs_accessor() {
    common::assert_classes_identical_to_kotlinc(
        "PrivateConstructorAccess",
        &common::portable_sources::for_jvm(SOURCE),
        &[
            "Meters",
            "Meters$Companion",
            "Meters$Maker",
            "Meters$described$1",
        ],
    );
}

/// A private constructor over a value class is not hidden behind the marker overload: kotlinc
/// calls the erased `<init>` from the class's own code, keeps the marker one only as the accessor a
/// nested class reaches it through, and names the erased one in `@Metadata`.
const PRIVATE_OUTER_CONSTRUCTOR: &str =
    include_str!("box_regressions/aPrivateConstructorOverAValueClassRuns.kt");

#[test]
fn a_private_constructor_over_a_value_class_names_its_erased_init() {
    common::assert_classes_identical_to_kotlinc(
        "PrivateOuterConstructor",
        &common::portable_sources::for_jvm(PRIVATE_OUTER_CONSTRUCTOR),
        &["Session", "Session$Opener"],
    );
}

/// A function reference and a suspend lambda are classes of their own, so they reach a private
/// constructor through its accessor, not the erased `<init>`.
#[test]
fn a_carrier_class_reaches_a_private_constructor_through_its_accessor() {
    let source = common::portable_sources::for_jvm(include_str!(
        "box_regressions/aPrivateConstructorBuiltByACarrierClass.kt"
    ));
    common::expect_box_ok_with_stdlib(&source, "PrivateCarrierConstructor");
    common::assert_classes_identical_to_kotlinc(
        "PrivateCarrierConstructor",
        &source,
        &["Plain$reference$1", "Keyed$reference$1"],
    );
}
