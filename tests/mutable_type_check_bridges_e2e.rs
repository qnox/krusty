//! A type-safe collection bridge tests a mutable collection or `MutableMap.MutableEntry` argument
//! through `TypeIntrinsics`, as `is` does: the JVM class alone cannot tell the two faces apart.
use super::common;

const SOURCE: &str = include_str!("box_regressions/mutableTypeChecksInCollectionBridges.kt");

#[test]
fn collection_bridges_test_mutable_types_through_type_intrinsics() {
    common::assert_class_code_matches_kotlinc(
        "mutableTypeChecksInCollectionBridges",
        SOURCE,
        "Entries",
    );
}
