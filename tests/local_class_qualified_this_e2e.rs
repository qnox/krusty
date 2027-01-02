use super::common;

// A member extension whose receiver has the type of an enclosing instance keeps the two apart
// inside a local class: each read takes its own captured value.
#[test]
fn a_qualified_this_is_the_enclosing_instance_beside_an_extension_receiver() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/LocalClassQualifiedThisBesideExtensionReceiver.kt"),
        "LocalClassQualifiedThisBesideExtensionReceiver",
    );
}
