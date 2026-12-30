//! The bridge for a generic property whose value class getter a class inherits.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassInheritedGetterBridge.kt");

#[test]
fn a_bridge_to_an_inherited_value_class_getter_calls_its_mangled_name() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassInheritedGetterBridge",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassInheritedGetterBridgeKt",
            "V",
            "FromInterface",
            "FromStored",
            "FromComputed",
            "FromDistantInterface",
            "Impl",
            "DelegatedNew",
            "DelegatedParam",
            "ImplSub",
            "DelegatedSub",
            "AbstractDelegated",
            "ConcreteDelegated",
        ],
    );
}
