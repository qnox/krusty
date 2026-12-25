//! Standalone conditionals under a declared expectation complete at that declared type while
//! preserving their branch-joined type for assignment smart-cast flow.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    let sources = [("Test.kt", source)];
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    let reference = common::kotlinc_box_files_result(&sources, "TestKt");
    assert_eq!(reference, "OK", "kotlinc runs the fixture");
    let krusty = common::compile_and_run_files_with_stdlib(&sources).expect("krusty runs fixture");
    assert_eq!(krusty, reference);
}

const SOURCE: &str = include_str!("box_regressions/declaredConditionalResultType.kt");

#[test]
fn declared_conditional_result_types_match_kotlinc() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    assert_matches_kotlinc(&source);
}
