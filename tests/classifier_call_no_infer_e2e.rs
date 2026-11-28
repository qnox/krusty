//! A classifier call's typed arguments infer its type variables only through parameters that take
//! part in inference. An `@NoInfer` value parameter of a companion member binds nothing, so
//! `C.pick("text") { it }` leaves `T` open and the call is rejected, as kotlinc rejects it; an
//! explicit type argument still types both the value and the lambda.

use super::common;

const PRELUDE: &str = "class C {\n\
    companion object {\n\
        @Suppress(\"INVISIBLE_MEMBER\", \"INVISIBLE_REFERENCE\")\n\
        fun <T> pick(value: @kotlin.internal.NoInfer T, block: (T) -> T): T = block(value)\n\
    }\n\
}\n";

fn compile(source: &str) -> common::CompilerDiagnosticResult {
    common::compiler_diagnostics(&[("Use.kt", source)], &[common::stdlib_jar()])
}

#[test]
fn a_no_infer_argument_leaves_a_companion_call_variable_open() {
    let source = format!("{PRELUDE}fun companion() = C.pick(\"text\") {{ it }}\n");
    let result = compile(&source);
    let reference_path = result
        .reference_stderr
        .split(':')
        .next()
        .expect("kotlinc diagnostic path");
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (
            1,
            format!(
                "{reference_path}:7:21: error: cannot infer type for type parameter 'T'. Specify it explicitly.\n\
                 fun companion() = C.pick(\"text\") {{ it }}\n{}^^^^\n\
                 {reference_path}:7:34: error: cannot infer type for type parameter 'T'. Specify it explicitly.\n\
                 fun companion() = C.pick(\"text\") {{ it }}\n{}^^^^^^\n",
                " ".repeat(20),
                " ".repeat(33)
            )
            .as_str()
        )
    );
    let krusty_path = result
        .krusty_stderr
        .split(':')
        .next()
        .expect("krusty diagnostic path");
    assert_eq!(
        (result.krusty_code, result.krusty_stderr.as_str()),
        (
            1,
            format!(
                "{krusty_path}:7:21: error: cannot infer type for type parameter 'T'. Specify it explicitly.\n\
                 fun companion() = C.pick(\"text\") {{ it }}\n{}^^^^\nkrusty: 1 error(s)\n",
                " ".repeat(20)
            )
            .as_str()
        )
    );
}

#[test]
fn an_explicit_type_argument_types_the_no_infer_value_and_the_lambda() {
    let source =
        format!("{PRELUDE}fun companion(): Int = C.pick<String>(\"text\") {{ it }}.length\n");
    let result = compile(&source);
    let reference_path = result
        .reference_stderr
        .split(':')
        .next()
        .expect("kotlinc warning path");
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (
            0,
            format!(
                "{reference_path}:3:31: warning: suppression of error 'INVISIBLE_REFERENCE' might compile and work, but the compiler behavior is UNSPECIFIED and WILL NOT BE PRESERVED. Please report your use case to the Kotlin issue tracker instead: https://kotl.in/issue\n\
                 @Suppress(\"INVISIBLE_MEMBER\", \"INVISIBLE_REFERENCE\")\n{}{}\n",
                " ".repeat(30),
                "^".repeat(21)
            )
            .as_str()
        )
    );
    assert_eq!((result.krusty_code, result.krusty_stderr.as_str()), (0, ""));
}
