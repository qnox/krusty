//! An `internal` primary constructor's `@Metadata` record, against kotlinc.
//!
//! `Constructor.flags` defaults to 6 (a public constructor) and is written only when it differs.
//! An internal constructor's visibility bits are 0, so kotlinc writes an explicit `flags: 0`; with
//! annotations it is 1. krusty omitted the field for an internal primary constructor, publishing
//! it as public to every Kotlin consumer: an ordinary class, a data class and a value class alike.

use super::common;

const SOURCE: &str = include_str!("box_regressions/internalConstructorsConstructInTheirModule.kt");

#[test]
fn the_constructor_record_keeps_its_internal_visibility() {
    common::assert_classes_identical_to_kotlinc(
        "InternalPrimaryConstructor",
        &common::portable_sources::for_jvm(SOURCE),
        &["Plain", "Annotated", "Data", "Wrapped"],
    );
}
