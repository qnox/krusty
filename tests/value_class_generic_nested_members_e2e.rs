//! A value class whose carrier is declared as a type parameter bounded by another value class
//! (`A<T : Inner<String>>(val inner: T)`) is a generic value to kotlinc's synthesized members: they
//! box it with the bound's `box-impl` and compare and render the box as an object, instead of
//! calling the bound's own `equals-impl0` / `toString-impl`. The portable runtime program is the
//! shared regression `box_regressions/GenericValueClassCarrierMembers.kt`.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/GenericValueClassCarrierMembers.kt");

fn jvm_program() -> String {
    krusty::conformance::prepare_test_source(PROGRAM, krusty::conformance::TestTarget::Jvm)
}

#[test]
fn synthesized_members_box_a_type_parameter_carrier() {
    let built = common::compare_with_kotlinc_plugin(
        "GenericNestedMembers",
        &jvm_program(),
        "A",
        &[common::stdlib_jar()],
        "1.8",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    for method in [
        "public static java.lang.String toString-impl(java.lang.String)",
        "public static boolean equals-impl(java.lang.String, java.lang.Object)",
        "public static final boolean equals-impl0(java.lang.String, java.lang.String)",
    ] {
        let reference = common::method_instructions(&built.reference, method);
        assert!(!reference.is_empty(), "kotlinc writes {method}");
        assert_eq!(
            common::method_instructions(&built.krusty, method),
            reference,
            "{method}"
        );
    }
}
