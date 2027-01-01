use super::common;

// A local class numbers its lambdas and local functions once for the whole class, as kotlinc does;
// the box suite compares this program's classes byte for byte.
#[test]
fn a_local_class_numbers_its_callables_across_members() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/LocalClassCallableNumbering.kt"),
        "LocalClassCallableNumbering",
    );
}

#[test]
fn a_local_class_numbers_a_functional_interface_adapter_in_source_order() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/LocalClassSamAdapterNumbering.kt"),
        "LocalClassSamAdapterNumbering",
    );
}

#[test]
fn a_top_level_class_named_with_an_at_sign_numbers_each_member_apart() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/AtSignClassIsNotALocalOwner.kt"),
        "AtSignClassIsNotALocalOwner",
    );
}
