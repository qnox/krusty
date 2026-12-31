//! `enum class E : I by value` delegates like any other class: the delegate is stored, the
//! forwarders follow the enum's `values`/`valueOf`/`entries`, and an entry with a body still
//! subclasses a concrete enum.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/enumInterfaceDelegation.kt");
const STEM: &str = "enumInterfaceDelegation";

#[test]
fn an_enum_forwards_to_its_interface_delegate() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    for class in [
        "WithEntryBody",
        "WithEntryBody$E1",
        "Plain",
        "FromParameter",
        "FromProperty",
        "FromProperty$E1",
        "Two",
    ] {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
