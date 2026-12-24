use super::common;

#[test]
fn try_catch_in_expressions_matches_kotlinc() {
    let source = include_str!("box_regressions/tryCatchInExpressionStackSpills.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("TryCatchInExpressionStackSpills.kt", source)])
            .differences();
    assert!(
        differences.is_empty(),
        "expected JVM bytecode identity for try/catch in expression positions:\n{}",
        differences.join("\n")
    );
    common::expect_box_ok_with_stdlib(source, "TryCatchInExpressionStackSpillsKt");
}

#[test]
fn inline_callee_with_try_stack_spill_matches_kotlinc_across_files() {
    let source = include_str!("box_regressions/inlineTryCatchStackSpillAcrossFiles.kt");
    let (kotlin, java) = krusty::conformance::split_files(source).expect("split");
    assert!(java.is_empty());
    let owned_sources: Vec<(String, &str)> = kotlin
        .iter()
        .map(|(name, text)| {
            let file_name = if name.ends_with(".kt") {
                name.clone()
            } else {
                format!("{name}.kt")
            };
            (file_name, text.as_str())
        })
        .collect();
    let sources: Vec<(&str, &str)> = owned_sources
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect();
    let differences = common::classes_against_kotlinc_module(&sources).differences();
    assert!(
        differences.is_empty(),
        "expected JVM bytecode identity for cross-file inline try/catch:\n{}",
        differences.join("\n")
    );
    common::expect_box_ok_files_with_stdlib(&sources, "MainKt");
}
