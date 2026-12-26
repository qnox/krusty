//! Smart casts (`IMPLICIT_CAST`) materialize only at the consumer's own physical reference slot,
//! including boxed value-class smart casts, named local initializers, assignments, returns, and
//! field writes.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

fn jvm_source() -> String {
    include_str!("box_regressions/smartCastConsumerMaterialization.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline")
}

#[test]
fn smart_cast_consumer_materialization_matches_kotlin_bytecode() {
    let source = jvm_source();
    let classes =
        common::classes_against_kotlinc_module(&[("smartCastConsumerMaterialization.kt", &source)]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>(),
        "complete class inventory"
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

#[test]
fn smart_cast_consumer_materialization_runs_like_kotlin() {
    let source = jvm_source();
    common::expect_box_same_as_kotlinc(&source, "SmartCastConsumerMaterialization");
}
