//! An enum answers `Comparable.compareTo` by ordinal through a bound, a shared receiver and a
//! checked interface call, as kotlinc does, on the JVM and on Native.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const SHARED_RECEIVER: &str =
    include_str!("box_regressions/EnumAndDeclaredComparableShareReceiver.kt");
const ORDERED_BY_ORDINAL: &str = include_str!("box_regressions/EnumComparableOrderedByOrdinal.kt");
const COLLECTION_BRIDGE: &str =
    include_str!("box_regressions/CollectionBridgeAnswersForeignArgumentNeutrally.kt");
const NON_ENUM_ARGUMENT: &str = include_str!("box_regressions/EnumComparedWithNonEnumFails.kt");

fn on_jvm_then_native(source: &str, stem: &str) {
    // The JVM/kotlinc run establishes the expected result before Native is held to it.
    expect_box_ok_with_stdlib(source, stem);
    expect_native_box(source, stem, "OK");
}

#[test]
fn an_enum_and_a_declared_comparable_share_one_generic_receiver() {
    on_jvm_then_native(SHARED_RECEIVER, "EnumAndDeclaredComparableShareReceiver");
}

#[test]
fn enum_entries_compare_by_ordinal_through_the_comparable_interface() {
    on_jvm_then_native(ORDERED_BY_ORDINAL, "EnumComparableOrderedByOrdinal");
}

#[test]
fn an_enum_compared_with_a_non_enum_throws_a_class_cast_exception() {
    on_jvm_then_native(NON_ENUM_ARGUMENT, "EnumComparedWithNonEnumFails");
}

#[test]
fn a_collection_bridge_answers_a_foreign_argument_without_throwing() {
    on_jvm_then_native(
        COLLECTION_BRIDGE,
        "CollectionBridgeAnswersForeignArgumentNeutrally",
    );
}
