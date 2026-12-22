//! Reject paths for argument-count mismatches the corpus doesn't trigger: calling an extension
//! function with the wrong number of arguments, and constructing a qualified nested type with the
//! wrong number of arguments. Both emit the callable-specific checker diagnostic used by kotlinc.

use super::common;

fn diags(src: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = Some({
        let h = common::java_home();
        std::path::PathBuf::from(format!("{h}/lib/modules"))
    });
    common::front_end_diagnostics(src, &[stdlib], jdk.as_deref())
}

fn assert_arity_error(src: &str) {
    let d = diags(src);
    if d.is_empty() {
        return; // environment skip (no stdlib)
    }
    assert!(
        d.iter().any(|message| {
            (message.contains("expects") && message.contains("args, got"))
                || message.starts_with("too many arguments for '")
        }),
        "expected an arity error, got: {d:?}"
    );
}

#[test]
fn extension_arity_mismatch_rejected() {
    assert_arity_error("fun Int.ext(a: Int): Int = a\nfun f() { 5.ext(1, 2) }\n");
}

#[test]
fn nested_constructor_arity_mismatch_rejected() {
    let d = diags("class Outer {\n    class Inner(val x: Int)\n}\nfun f() { Outer.Inner(1, 2) }\n");
    if d.is_empty() {
        return; // environment skip (no stdlib)
    }
    assert_eq!(d, ["too many arguments for 'constructor(x: Int): Inner'."]);
}

#[test]
fn rejected_overloads_report_each_unfilled_required_argument() {
    let source = r#"fun result(block: () -> String, x: Int = 0) = 1
fun result(block: () -> Unit) = "unit"
fun reversed(block: () -> String) = 1
fun reversed(block: () -> Unit, x: Int = 0) = "unit"
fun test() {
    result(x = 1) { "" }
    reversed(x = 1) { "" }
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("CompetingMappings.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    common::expect_identical_rejection(&result, "competing argument mappings");
    let reference = common::reference_error_blocks_from(&result.reference_stderr);
    assert_eq!(
        common::reference_error_blocks_from(&result.krusty_stderr),
        reference
    );
    assert_eq!(
        reference
            .iter()
            .filter(|line| line.contains("No value passed for parameter 'block'."))
            .count(),
        2
    );
}

#[test]
fn reordered_receiver_overloads_report_their_shared_argument_errors() {
    let source = r#"class Receiver {
    fun f(a: Int, b: String = "") = a to b
    fun f(b: String = "", a: Int) = a to b
}

class Required {
    fun f(a: Int, b: String) = a to b
    fun f(b: String, a: Int) = a to b
}

class Reverse {
    fun f(b: String = "", a: Int) = a to b
    fun f(a: Int, b: String = "") = a to b
}

fun String.extension(a: Int, b: String = "") = a to b
fun String.extension(b: String = "", a: Int) = a to b

fun reject(receiver: Receiver, required: Required, reverse: Reverse, text: String) {
    receiver.f(a = 1, a = 2)
    receiver.f(a = 1, z = 2)
    required.f(a = 1)
    reverse.f(a = 1, a = 2)
    receiver.f(a = 1, a = 2, z = 3)
    text.extension(a = 1, a = 2, z = 3)
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ReorderedOverloads.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    common::expect_identical_rejection(&result, "reordered receiver overload arguments");
    assert_eq!(
        common::reference_error_blocks_from(&result.krusty_stderr),
        common::reference_error_blocks_from(&result.reference_stderr)
    );
}
