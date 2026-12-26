//! Bytecode parity against kotlinc for written upcasts whose operand is already a subtype.

use super::common;

const SOURCE: &str = include_str!("box_regressions/explicitUpcastKept.kt");

#[test]
fn written_upcasts_match_kotlinc_bytes() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    let classes = common::classes_against_kotlinc_module(&[("ExplicitUpcastKept.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn written_upcasts_run() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    common::expect_box_ok_with_stdlib(&source, "ExplicitUpcastKept");
}
