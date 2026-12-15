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
    let lib = "\
fun zap(s: String) = s
inline fun tryZap(string: String, fn: (String) -> String) =
    fn(try { zap(string) } catch (e: Exception) { \"\" })
";
    let main = "\
fun box(): String = tryZap(\"OK\") { it }
";
    let differences =
        common::classes_against_kotlinc_module(&[("Lib.kt", lib), ("Main.kt", main)]).differences();
    assert!(
        differences.is_empty(),
        "expected JVM bytecode identity for cross-file inline try/catch:\n{}",
        differences.join("\n")
    );
    let combined = format!("{lib}\n{main}");
    common::expect_box_ok_with_stdlib(&combined, "MainKt");
}
