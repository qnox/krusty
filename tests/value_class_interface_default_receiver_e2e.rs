//! A value class calling a default-argument member it inherits from an interface passes its box
//! to the interface's static `$default` stub, whose receiver is the interface, as kotlinc does.
//! krusty boxed the `Long` carrier with `Long.valueOf`, which the stub's interface call rejects.

use super::common;

const SRC: &str = include_str!("box_regressions/anInheritedDefaultCallOnAValueClassRuns.kt");

#[test]
fn an_inherited_default_call_boxes_its_value_class_receiver() {
    let built = common::compare_with_kotlinc_plugin(
        "InterfaceDefaultReceiver",
        &common::portable_sources::for_jvm(SRC),
        "InterfaceDefaultReceiverKt",
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let method = "public static final long call()";
    let reference = common::method_instructions(&built.reference, method);
    assert!(!reference.is_empty(), "kotlinc writes {method}");
    assert_eq!(
        common::method_instructions(&built.krusty, method),
        reference
    );
}
