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

/// The synthesized `equals-impl` of this class is the first method whose frame names `String`, so
/// the constant-pool order of its `LocalVariableTable` names against that frame class shows: kotlinc
/// interns a local's name and descriptor before the frame classes of its method.
#[test]
fn the_class_is_byte_identical_to_kotlincs() {
    let classes =
        common::classes_against_kotlinc_module(&[("GenericNestedMembers.kt", &jvm_program())]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>(),
        "the complete emitted class inventory must match"
    );
    let differences = classes
        .reference
        .iter()
        .filter_map(|(name, reference)| {
            let ours = &classes.krusty[name];
            (reference != ours).then(|| common::exact_class_difference(name, reference, ours))
        })
        .collect::<Vec<_>>();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
