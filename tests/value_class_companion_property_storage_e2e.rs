//! Where a value class's companion properties are stored, against kotlinc.
//!
//! kotlinc stores a value class's companion property as it does an ordinary class's: a private
//! static field of the value class itself, initialized in its `<clinit>` after the `Companion`
//! instance, which the companion's accessors reach through `access$getX$cp`/`access$setX$cp`. krusty
//! kept every such field as an instance field of `Companion`, initialized by its constructor.

use super::common;

const SOURCE: &str = include_str!("box_regressions/companionPropertiesRun.kt");

#[test]
fn companion_properties_are_statics_of_the_value_class() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassCompanionStorage",
        &common::portable_sources::for_jvm(SOURCE),
        &["Text", "Text$Companion"],
    );
}

/// An `init` block moves the whole companion initializer to the value class's `<clinit>`, in
/// source order, over every kind of stored companion property.
const WITH_INIT: &str = include_str!("box_regressions/companionInitializerRuns.kt");

#[test]
fn companion_initializer_runs_in_the_value_class_clinit() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassCompanionInit",
        &common::portable_sources::for_jvm(WITH_INIT),
        &["Id"],
    );
}

/// The debug tables of a companion property's mangled accessors, against kotlinc.
///
/// A companion property typed as a value class is stored as a static of the outer class, and the
/// companion keeps its accessors under their mangled names (`getZero-eEFUqEU`). kotlinc writes them
/// as it writes any accessor: the getter maps the property's line and names `this`, and the setter
/// also names its `<set-?>` parameter. krusty described the getter under its unmangled spelling,
/// which names no method, so the mangled one had no tables, in a value class's companion and an
/// ordinary one's.
const MANGLED_ACCESSORS: &str = include_str!("box_regressions/mangledCompanionAccessorsRun.kt");

#[test]
fn mangled_companion_accessors_carry_debug_tables() {
    common::assert_classes_identical_to_kotlinc(
        "CompanionValueClassAccessorDebug",
        &common::portable_sources::for_jvm(MANGLED_ACCESSORS),
        &["Id$Companion", "Holder$Companion", "Id", "Holder"],
    );
}

/// The metadata of a delegated companion property, against kotlinc.
///
/// A companion property's `x$delegate` is stored as a static of the outer class, like the backing
/// field of an ordinary companion property. kotlinc's companion `@Metadata` still names that field
/// in the property's JVM signature (`lazyTwo$delegate:Lkotlin/Lazy;`); krusty wrote no field
/// signature for it, in a value class's companion and an ordinary class's.
const LAZY_DELEGATES: &str = include_str!("box_regressions/companionDelegatesRun.kt");

#[test]
fn companion_delegate_field_is_in_the_companion_metadata() {
    common::assert_classes_identical_to_kotlinc(
        "CompanionLazyDelegateMetadata",
        &common::portable_sources::for_jvm(LAZY_DELEGATES),
        &["Id$Companion", "Holder$Companion"],
    );
}

/// The line tables around a hoisted companion delegate, against kotlinc.
///
/// The outer `<clinit>` stores each companion `x$delegate` on its property's declaration line, as
/// it stores an ordinary hoisted property; krusty looked the line up by the field's spelling, which
/// names no property, and wrote no entry. A getter returning a value class through `lazy` returns
/// to its line at the `ireturn`, after the inlined `getValue` and the `unbox-impl` that adapts its
/// result; krusty marked the line at the adaptation instead.
const LAZY_VALUE_DELEGATES: &str =
    include_str!("box_regressions/hoistedCompanionValueDelegatesRun.kt");

#[test]
fn hoisted_companion_delegates_keep_their_lines() {
    common::assert_classes_identical_to_kotlinc(
        "CompanionLazyValueDelegates",
        &common::portable_sources::for_jvm(LAZY_VALUE_DELEGATES),
        &["Id", "Id$Companion", "Holder", "Holder$Companion"],
    );
}
