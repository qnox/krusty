//! A `super` call inside a value-class member runs on the boxed value: kotlinc's static `-impl`
//! boxes its carrier with `box-impl` and `invokespecial`s the supertype's member on the box. Boxing
//! the carrier as its primitive wrapper instead fails verification (`Integer` is not the class).

use super::common;

const SRC: &str = include_str!("box_regressions/superCallsOnValueClassesRun.kt");

/// The same calls when the carrier is a type parameter: the class's representation is the
/// parameter's erased bound (`int`, `String`, `Object`, a value class's own carrier, an interface),
/// and the receiver is boxed with the class's `box-impl` as before.
const GENERIC_SRC: &str = include_str!("box_regressions/superCallsOnGenericValueClassesRun.kt");

/// `member`'s instructions, call targets included, match kotlinc's.
fn assert_same_instructions(class: &str, member: &str) {
    assert_same_instructions_in(&common::portable_sources::for_jvm(SRC), class, member);
}

/// `member`'s instructions in `source`'s `class`, call targets included, match kotlinc's.
fn assert_same_instructions_in(source: &str, class: &str, member: &str) {
    let built = common::compare_with_kotlinc_plugin(
        "ValueClassSuperCall",
        source,
        class,
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let reference = common::method_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc emits {class}.{member}");
    assert_eq!(
        common::method_instructions(&built.krusty, member),
        reference
    );
}

#[test]
fn an_interface_super_call_boxes_the_receiver() {
    assert_same_instructions("Tag", "greet-impl(long);");
}

#[test]
fn an_any_super_call_boxes_the_receiver() {
    assert_same_instructions("Id", "identity-impl(int);");
}

#[test]
fn a_reference_carrier_boxes_the_receiver() {
    assert_same_instructions("Name", "greet-impl(java.lang.String);");
    assert_same_instructions("Name", "identity-impl(java.lang.String);");
}

#[test]
fn a_nullable_reference_carrier_boxes_the_receiver() {
    assert_same_instructions("MaybeName", "greet-impl(java.lang.String);");
    assert_same_instructions("MaybeName", "identity-impl(java.lang.String);");
}

#[test]
fn a_primitive_bounded_carrier_boxes_the_receiver() {
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "IntBound",
        "greet-impl(int);",
    );
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "IntBound",
        "identity-impl(int);",
    );
}

#[test]
fn a_reference_bounded_carrier_boxes_the_receiver() {
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "TextBound",
        "greet-impl(java.lang.String);",
    );
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "TextBound",
        "identity-impl(java.lang.String);",
    );
}

#[test]
fn an_unbounded_carrier_boxes_the_receiver() {
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "Loose",
        "greet-impl(java.lang.Object);",
    );
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "Loose",
        "identity-impl(java.lang.Object);",
    );
}

#[test]
fn a_value_class_bounded_carrier_boxes_the_receiver() {
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "StampBound",
        "greet-impl(long);",
    );
}

#[test]
fn an_interface_bounded_carrier_boxes_the_receiver() {
    assert_same_instructions_in(
        &common::portable_sources::for_jvm(GENERIC_SRC),
        "GreeterBound",
        "greet-impl(Greeter);",
    );
}
