//! `@OverloadResolutionByLambdaReturnType` families such as `flatMap` over `(T) -> Iterable<R>`
//! and `(T) -> Sequence<R>` take the same lambda inputs and differ only in the lambda's result.
//! The lambda body chooses the overload, so it is not checked against the first candidate's
//! result type, with or without an expected call result, and inside a SAM-converted lambda.
//!
//! The refinement is the specification's, not a general rule: a tie without the annotation is an
//! ambiguity, a unique most specific candidate keeps its own result for the lambda, and only the
//! nearest callable-tower rung competes.

use super::common;
use crate::diagnostics_parity_support::errors;

const SOURCE: &str = "fun interface Languages { fun of(x: Int): Sequence<String> }\n\
fun sequenceBody(s: Sequence<Int>): Sequence<String> = s.flatMap { sequenceOf(\"s$it\") }\n\
fun iterableBody(s: Sequence<Int>): Sequence<String> = s.flatMap { listOf(\"i$it\") }\n\
fun inferred(s: Sequence<Int>) = s.flatMap { p -> sequenceOf(\"n$p\") }\n\
fun listOfSequences(s: List<Int>): List<String> = s.flatMap { sequenceOf(\"l$it\") }\n\
fun combined(providers: Sequence<Languages>): Languages = Languages { x ->\n\
    providers.flatMap { provider ->\n\
        provider.of(x)\n\
    }\n\
}\n\
fun box(): String {\n\
    val s = sequenceOf(1, 2)\n\
    val all = sequenceBody(s).toList() + iterableBody(s).toList() + inferred(s).toList() +\n\
        listOfSequences(listOf(3)) +\n\
        combined(sequenceOf(Languages { sequenceOf(\"a$it\") })).of(4).toList()\n\
    return if (all.joinToString() == \"s1, s2, i1, i2, n1, n2, l3, a4\") \"OK\" else all.joinToString()\n\
}\n";

#[test]
fn a_lambda_body_selects_its_result_overload_like_kotlinc() {
    common::expect_box_ok_with_stdlib(SOURCE, "LambdaReturnOverload");
    let classes = common::classes_against_kotlinc_module(&[("LambdaReturnOverload.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

/// Each diagnostic as its message lines. kotlinc follows every message with the source line and
/// a caret line, which krusty does not print.
fn diagnostic_blocks(output: &str, echoes_source: bool) -> Vec<Vec<String>> {
    let mut blocks: Vec<Vec<String>> = Vec::new();
    for line in output.lines() {
        if line.starts_with("krusty: ") {
            continue;
        }
        if line.contains(": error: ") || line.contains(": warning: ") {
            blocks.push(vec![line
                .rsplit_once(".kt:")
                .map_or(line, |(_, at)| at)
                .to_string()]);
        } else if let Some(block) = blocks.last_mut() {
            block.push(line.to_string());
        }
    }
    if echoes_source {
        for block in &mut blocks {
            block.truncate(block.len().saturating_sub(2));
        }
    }
    blocks
}

fn assert_diagnostics_match_kotlinc(file: &str, source: &str, expected: &[&[&str]]) {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(&[(file, source)], std::slice::from_ref(&stdlib));
    assert_eq!(result.krusty_code, 1, "krusty's exit status for {file}");
    assert_eq!(result.reference_code, 1, "kotlinc's exit status for {file}");
    assert_eq!(result.krusty_stdout, "", "krusty's stdout for {file}");
    assert_eq!(
        errors(&result.krusty_stderr),
        errors(&result.reference_stderr)
    );
    let krusty = diagnostic_blocks(&result.krusty_stderr, true);
    assert_eq!(krusty, diagnostic_blocks(&result.reference_stderr, true));
    assert_eq!(
        krusty,
        expected
            .iter()
            .map(|block| block
                .iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );
}

#[test]
fn an_unannotated_result_overload_tie_is_ambiguous_like_kotlinc() {
    // The distinct JVM names avoid a descriptor clash.
    let source = "@JvmName(\"pickString\")\n\
fun Int.pick(f: (Int) -> String): String = \"s\"\n\
@JvmName(\"pickInt\")\n\
fun Int.pick(f: (Int) -> Int): String = \"i\"\n\
fun bad() = 1.pick { it.toString() }\n\
fun named() = 1.pick { x -> x.toString() }\n\
fun declared(): String = 1.pick { x: Int -> x + 1 }\n";
    const CANDIDATES: [&str; 2] = [
        "fun Int.pick(f: (Int) -> String): String",
        "fun Int.pick(f: (Int) -> Int): String",
    ];
    assert_diagnostics_match_kotlinc(
        "UnannotatedPick.kt",
        source,
        &[
            &[
                "5:15: error: overload resolution ambiguity between candidates:",
                CANDIDATES[0],
                CANDIDATES[1],
            ],
            &["5:22: error: unresolved reference 'it'."],
            &[
                "6:17: error: overload resolution ambiguity between candidates:",
                CANDIDATES[0],
                CANDIDATES[1],
            ],
            &["6:24: error: cannot infer type for value parameter 'x'. Specify it explicitly."],
            &[
                "7:28: error: overload resolution ambiguity between candidates:",
                CANDIDATES[0],
                CANDIDATES[1],
            ],
        ],
    );
}

#[test]
fn a_unique_most_specific_candidate_keeps_its_result_like_kotlinc() {
    // `(Int) -> String` is more specific than `(Int) -> CharSequence`, so the lambda is checked
    // against `String` and is not refined to the `CharSequence` overload its body would fit.
    let source = "@file:OptIn(kotlin.experimental.ExperimentalTypeInference::class)\n\
@OverloadResolutionByLambdaReturnType\n\
@JvmName(\"pickChars\")\n\
fun Int.pick(f: (Int) -> CharSequence): String = \"c\"\n\
@OverloadResolutionByLambdaReturnType\n\
@JvmName(\"pickString\")\n\
fun Int.pick(f: (Int) -> String): String = \"s\"\n\
fun good() = 1.pick { StringBuilder(it) }\n";
    assert_diagnostics_match_kotlinc(
        "WinnerPick.kt",
        source,
        &[&["8:23: error: return type mismatch: expected 'String', actual 'StringBuilder'."]],
    );
}

#[test]
fn a_tie_with_different_lambda_inputs_is_not_refined_by_the_result_like_kotlinc() {
    // The most specific forms take `(Int)` and `(String)`, so their tie is not a lambda-result
    // tie; the generic form they dominate does not come back to resolve it.
    let source = "@file:OptIn(kotlin.experimental.ExperimentalTypeInference::class)\n\
@OverloadResolutionByLambdaReturnType\n\
@JvmName(\"fInt\")\n\
fun f(g: (Int) -> Double): Int = 1\n\
@OverloadResolutionByLambdaReturnType\n\
@JvmName(\"fString\")\n\
fun f(g: (String) -> Float): Int = 2\n\
@OverloadResolutionByLambdaReturnType\n\
@JvmName(\"fAny\")\n\
fun <T> f(g: (Nothing) -> T): Int = 3\n\
fun t() = f { x -> Any() }\n";
    assert_diagnostics_match_kotlinc(
        "DifferentInputs.kt",
        source,
        &[
            &[
                "11:11: error: overload resolution ambiguity between candidates:",
                "fun f(g: (Int) -> Double): Int",
                "fun f(g: (String) -> Float): Int",
                "fun <T> f(g: (Nothing) -> T): Int",
            ],
            &["11:15: error: cannot infer type for value parameter 'x'. Specify it explicitly."],
        ],
    );
}

#[test]
fn an_annotated_result_overload_tie_is_refined_by_the_lambda_body_like_kotlinc() {
    // Each overload lives in its own file facade, so the two need no distinct JVM names.
    let string_pick = "@file:OptIn(kotlin.experimental.ExperimentalTypeInference::class)\n\
\n\
@OverloadResolutionByLambdaReturnType\n\
fun Int.pick(f: (Int) -> String): String = \"s\" + f(this)\n";
    let int_pick = "@file:OptIn(kotlin.experimental.ExperimentalTypeInference::class)\n\
\n\
@OverloadResolutionByLambdaReturnType\n\
fun Int.pick(f: (Int) -> Int): String = \"i\" + f(this)\n";
    let main = "fun box(): String {\n\
    val picked = 1.pick { it + 1 } + 1.pick { it.toString() }\n\
    return if (picked == \"i2s1\") \"OK\" else picked\n\
}\n";
    let sources = [
        ("StringPick.kt", string_pick),
        ("IntPick.kt", int_pick),
        ("AnnotatedPick.kt", main),
    ];
    common::expect_box_ok_files_with_stdlib(&sources, "AnnotatedPick");
    assert_eq!(
        common::kotlinc_box_files_result(&sources, "AnnotatedPickKt"),
        "OK"
    );
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn a_nearer_scope_rung_keeps_its_result_context_like_kotlinc() {
    // An explicit import and a current-package declaration both sit at rank zero of their own
    // scope rung, at the same receiver distance. The explicitly imported `List` overload is
    // nearer, so `emptyList()` is checked against `List<String>` and the farther `Set` overload
    // never competes for the lambda's result.
    let near = "package lib\n\
\n\
fun Int.pick(f: (Int) -> List<String>): String = \"near\" + f(this).size\n";
    let main = "package app\n\
\n\
import lib.pick\n\
\n\
fun Int.pick(f: (Int) -> Set<String>): String = \"far\" + f(this).size\n\
\n\
fun box(): String {\n\
    val picked = 1.pick { emptyList() }\n\
    return if (picked == \"near0\") \"OK\" else picked\n\
}\n";
    let sources = [("Near.kt", near), ("Main.kt", main)];
    common::expect_box_ok_files_with_stdlib(&sources, "NearerRungPick");
    assert_eq!(
        common::kotlinc_box_files_result(&sources, "app.MainKt"),
        "OK"
    );
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

// Every pair's alternatives both take the trailing lambda, and each pair is equally specific, so
// kotlinc's ordinary discrimination picks the winner before the lambda is analyzed: no omitted
// default, no vararg, and a non-generic declaration. The JVM descriptors differ, so no JvmName.
const PRIORITY_DECLARATIONS: &str =
    "fun <T> Int.pick(suffix: String = \"!\", f: (Int) -> T): String = \"d\" + f(this) + suffix\n\
fun <T> Int.pick(f: (Int) -> T): T = f(this)\n\
fun <T> Int.tag(vararg extra: Int, f: (Int) -> T): String = \"v\" + f(this) + extra.size\n\
fun <T> Int.tag(f: (Int) -> T): T = f(this)\n\
fun Int.gen(f: (Int) -> Int): String = \"n\" + f(this)\n\
fun <T> Int.gen(f: (Int) -> T): T = f(this)\n";

#[test]
fn an_ordinary_winner_by_defaults_varargs_or_genericity_shapes_the_lambda_like_kotlinc() {
    // kotlinc 2.4.21 prints `2 6 n2`: the winners without a default and without a vararg return
    // the lambda's `Int`, and the non-generic `gen` its own `String`.
    let source = format!(
        "{PRIORITY_DECLARATIONS}fun box(): String {{\n\
    val a: Int = 1.pick {{ it + 1 }}\n\
    val b: Int = 2.tag {{ it * 3 }}\n\
    val c: String = 3.gen {{ it - 1 }}\n\
    val r = \"$a $b $c\"\n\
    return if (r == \"2 6 n2\") \"OK\" else r\n\
}}\n"
    );
    common::expect_box_ok_with_stdlib(&source, "PriorityPick");
    let classes = common::classes_against_kotlinc_module(&[("PriorityPick.kt", &source)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn an_ordinary_winner_by_defaults_varargs_or_genericity_keeps_its_result_like_kotlinc() {
    let source = format!(
        "{PRIORITY_DECLARATIONS}fun bad(): String = 1.pick {{ it + 1 }}\n\
fun worse(): String = 2.tag {{ it * 3 }}\n\
fun worst() = 3.gen {{ it.toString() }}\n"
    );
    assert_diagnostics_match_kotlinc(
        "PriorityMismatch.kt",
        &source,
        &[
            &["7:30: error: return type mismatch: expected 'String', actual 'Int'."],
            &["8:31: error: return type mismatch: expected 'String', actual 'Int'."],
            &["9:23: error: return type mismatch: expected 'Int', actual 'String'."],
        ],
    );
}

#[test]
fn a_result_tie_across_different_argument_mappings_is_ambiguous_like_kotlinc() {
    // The trailing lambda maps to the second parameter of the defaulted or vararg overload and to
    // the only parameter of the other, so the two are compared through each one's own mapping.
    // Their function types are incomparable, and the lambda's result does not refine an
    // unannotated tie: every call is ambiguous, with no other diagnostic in signature position.
    let source = "fun Int.pick(suffix: String = \"!\", f: (Int) -> String): String = \"d\" + f(this) + suffix\n\
fun Int.pick(f: (Int) -> Int): String = \"p\" + f(this)\n\
fun Int.tag(vararg extra: Int, f: (Int) -> String): String = \"v\" + f(this) + extra.size\n\
fun Int.tag(f: (Int) -> Int): String = \"t\" + f(this)\n\
fun bad() = 1.pick { it.toString() }\n\
fun worse() = 2.tag { \"x$it\" }\n";
    const PICK: [&str; 2] = [
        "fun Int.pick(suffix: String = ..., f: (Int) -> String): String",
        "fun Int.pick(f: (Int) -> Int): String",
    ];
    const TAG: [&str; 2] = [
        "fun Int.tag(vararg extra: Int, f: (Int) -> String): String",
        "fun Int.tag(f: (Int) -> Int): String",
    ];
    assert_diagnostics_match_kotlinc(
        "MappedPick.kt",
        source,
        &[
            &[
                "5:15: error: overload resolution ambiguity between candidates:",
                PICK[0],
                PICK[1],
            ],
            &["5:22: error: unresolved reference 'it'."],
            &[
                "6:17: error: overload resolution ambiguity between candidates:",
                TAG[0],
                TAG[1],
            ],
            &["6:26: error: unresolved reference 'it'."],
        ],
    );
}
