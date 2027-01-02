use super::common;

// A delegation inside a body reads the delegate's properties before that body's classifiers
// publish them into the module index.
#[test]
fn a_delegate_declared_in_the_checked_body_forwards_its_properties() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/DelegationToLocalClassifierWithProperties.kt"),
        "DelegationToLocalClassifierWithProperties",
    );
}
