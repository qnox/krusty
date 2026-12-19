//! A bridge to a value class's own member for a generic supertype member that also declares a
//! value-class parameter of its own.
//!
//! `Store<T>.put(id: Id, value: T)` is `put-<hash>(ILjava/lang/Object;)` on the interface: its
//! own `Id` parameter mangles the name and is passed as `Id`'s carrier, while `T` erases to
//! `Object`. A value class implementing `Store<Id>` keeps its member as a static over the carrier
//! and declares a bridge on the box under the interface's mangled name. Only the `T` slot arrives
//! boxed: the bridge unboxes that argument and passes the `Id` carrier (an `int`, or the `String`
//! of a reference-backed `Name`) through as it is. An ordinary class implementing the same
//! interface takes the same bridge.

use super::common;

const SOURCE: &str = include_str!("box_regressions/callsThroughTheInterfaceReachTheOverrides.kt");

#[test]
fn the_bridges_are_kotlincs_classes() {
    common::assert_classes_identical_to_kotlinc(
        "CarrierParameterBridge",
        &common::portable_sources::for_jvm(SOURCE),
        &["Shelf", "Rack", "Store"],
    );
}
