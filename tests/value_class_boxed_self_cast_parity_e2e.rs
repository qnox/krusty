//! Bytecode parity against kotlinc for written self-casts and upcasts over boxed value classes.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassBoxedSelfCast.kt");

#[test]
fn boxed_value_class_self_casts_and_upcasts_match_kotlinc_bytes() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    let classes =
        common::classes_against_kotlinc_module(&[("ValueClassBoxedSelfCast.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn boxed_value_class_self_casts_and_upcasts_run() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    common::expect_box_ok_with_stdlib(&source, "ValueClassBoxedSelfCast");
}
