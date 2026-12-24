//! A single-operand template of a value class is the `String` its `toString-impl` answers, so
//! kotlinc does not wrap it in `String.valueOf(Object)`.

use super::common;

// PLATFORM-SPECIFIC: this compares the JVM classes' bytes with kotlinc's; the portable behavior is
// the shared regression every backend runs.
const PROGRAM: &str = include_str!("box_regressions/ValueClassSingleTemplate.kt");

fn jvm_program() -> String {
    krusty::conformance::prepare_test_source(PROGRAM, krusty::conformance::TestTarget::Jvm)
}

#[test]
fn a_value_class_single_template_is_not_wrapped_in_value_of() {
    let classes =
        common::classes_against_kotlinc_module(&[("ValueClassSingleTemplate.kt", &jvm_program())]);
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
