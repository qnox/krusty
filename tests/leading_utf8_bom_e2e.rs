//! A leading UTF-8 byte-order mark is not source text.
//!
//! kotlinc ignores U+FEFF when it is the first character, including before a shebang, and
//! columns on that line do not count it. The rendered excerpt omits it too, so the caret
//! sits on the same visible column. A mark later in the file stays a syntax error.

use super::common;

fn assert_diagnostics(source: &str, blocks: &[&str]) {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Main.kt", source)],
        &[common::stdlib_jar()],
        &[],
    );
    let render = |diagnostics: &[common::CompilerError]| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}:{}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    let errors = blocks
        .iter()
        .copied()
        .filter(|line| !line.starts_with("| "))
        .collect::<Vec<_>>();
    assert_eq!(kotlinc_errors, errors, "kotlinc diagnostic list");
    assert_eq!(
        kotlinc_errors.len(),
        errors.len(),
        "kotlinc diagnostic count"
    );
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "diagnostic list\n{krusty_output}"
    );
    assert_eq!(
        krusty_errors.len(),
        kotlinc_errors.len(),
        "diagnostic count"
    );
    let krusty_blocks = common::rendered_error_blocks(&krusty_output, false);
    let kotlinc_blocks = common::rendered_error_blocks(&result.reference_stderr, false);
    assert_eq!(kotlinc_blocks, blocks, "kotlinc excerpt");
    assert_eq!(
        krusty_blocks, kotlinc_blocks,
        "excerpt and caret\n{krusty_output}"
    );
    let code = i32::from(!errors.is_empty());
    assert_eq!(
        result.reference_code, code,
        "kotlinc exit: {}",
        result.reference_stderr
    );
    assert_eq!(result.krusty_code, code, "krusty exit: {krusty_output}");
}

#[test]
fn a_leading_byte_order_mark_is_not_a_diagnostic() {
    assert_diagnostics("\u{feff}fun box() = \"OK\"\n", &[]);
}

#[test]
fn a_leading_byte_order_mark_before_a_shebang_is_not_a_diagnostic() {
    assert_diagnostics("\u{feff}#!/usr/bin/env kotlin\nfun box() = \"OK\"\n", &[]);
}

#[test]
fn a_leading_byte_order_mark_does_not_shift_columns() {
    assert_diagnostics(
        "\u{feff}val top: Any = this\n",
        &[
            "Main.kt:1:16: 'this' is not defined in this context.",
            "| val top: Any = this",
            "|                ^^^^",
        ],
    );
    assert_diagnostics(
        "\u{feff}fun box(): String = 1\n",
        &[
            "Main.kt:1:21: return type mismatch: expected 'String', actual 'Int'.",
            "| fun box(): String = 1",
            "|                     ^",
        ],
    );
}
