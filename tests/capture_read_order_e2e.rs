//! A lambda or local function takes the values it captures out of an object's storage where its
//! body reads them, as kotlinc orders them.

use super::common;

// PLATFORM-SPECIFIC: compare every JVM class of the shared program with kotlinc's.
#[test]
fn captures_from_object_storage_are_taken_in_the_order_the_body_reads_them() {
    let source = include_str!("box_regressions/storageCapturesInReadOrder.kt");
    for class in [
        "StorageCapturesInReadOrderKt",
        "StorageCapturesInReadOrderKt$compound$1",
        "StorageCapturesInReadOrderKt$delegatedFromStorage$Local",
        "StorageCapturesInReadOrderKt$initializer$1",
        "Outer",
        "Outer$localFunction$o$1",
        "Outer$method$1",
        "Outer$nested$1",
    ] {
        common::assert_class_matches_kotlinc("storageCapturesInReadOrder", source, class);
    }
    common::expect_box_same_as_kotlinc(source, "storageCapturesInReadOrderRun");
}
