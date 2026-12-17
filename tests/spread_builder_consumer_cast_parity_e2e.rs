//! Bytecode parity against kotlinc for consumers of `SpreadBuilder.toArray` results.

use super::common;

const SOURCE: &str = include_str!("box_regressions/spreadBuilderConsumerCast.kt");

#[test]
fn spread_builder_consumer_cast_matches_kotlinc_bytes() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let classes =
        common::classes_against_kotlinc_module(&[("SpreadBuilderConsumerCast.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn spread_builder_consumer_cast_program_runs() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::expect_box_ok_with_stdlib(&source, "SpreadBuilderConsumerCast");
}
