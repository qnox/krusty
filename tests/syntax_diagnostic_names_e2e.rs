//! A lexer or parser error is kotlinc's `SYNTAX`: with `-Xrender-internal-diagnostic-names`,
//! krusty prints the same complete, ordered errors as kotlinc, name, message and position.

use std::process::Command;

use super::common;

fn assert_rendered_like_kotlinc(tag: &str, source: &str) {
    assert_syntax_errors_like_kotlinc(tag, source, false);
}

/// With `only_syntax`, compare just the `[SYNTAX]` errors: kotlinc goes on to report semantic
/// errors in a file with a syntax error, which krusty does not report yet.
fn assert_syntax_errors_like_kotlinc(tag: &str, source: &str, only_syntax: bool) {
    // Recorded kotlinc diagnostics retain the source path, so keep it stable across processes.
    let dir = std::path::PathBuf::from("target/test-sources/syntax-diagnostic-names").join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Case.kt");
    std::fs::write(&path, source).unwrap();
    let flags = [
        "-Xrender-internal-diagnostic-names".to_string(),
        "-no-reflect".to_string(),
        "-d".to_string(),
        dir.join("reference-out").display().to_string(),
        path.display().to_string(),
    ];
    let (_code, reference_stderr) = common::byte_dump::with_recorded_diagnostics(|| {
        common::kotlinc_compile(&flags).expect("reference compiler unavailable")
    });
    let mut reference = common::compiler_errors(&reference_stderr);
    if only_syntax {
        reference.retain(|error| error.message.starts_with("[SYNTAX] "));
    }
    assert!(!reference.is_empty(), "{tag}: kotlinc reported no error");
    assert!(
        reference
            .iter()
            .all(|error| error.message.starts_with("[SYNTAX] ")),
        "{tag}: the case must produce only SYNTAX errors in kotlinc: {reference:?}"
    );

    let output = Command::new(common::krusty_binary())
        .args(["-Xrender-internal-diagnostic-names", "-no-reflect", "-d"])
        .arg(dir.join("krusty-out"))
        .arg(&path)
        .output()
        .expect("run krusty");
    let mut krusty = common::compiler_errors(&String::from_utf8_lossy(&output.stderr));
    if only_syntax {
        krusty.retain(|error| error.message.starts_with("[SYNTAX] "));
    }
    assert_eq!(krusty, reference, "{tag}");
}

#[test]
fn a_missing_closing_brace_is_syntax() {
    assert_rendered_like_kotlinc("missing-brace", "fun f() {\n");
}

#[test]
fn an_unclosed_comment_is_syntax() {
    assert_rendered_like_kotlinc("unclosed-comment", "/* abc\n");
}

#[test]
fn a_misplaced_member_is_syntax() {
    assert_rendered_like_kotlinc("member", "class A { 1 }\n");
    assert_rendered_like_kotlinc("interface-member", "interface I { 1 }\n");
    assert_rendered_like_kotlinc("object-member", "object O { 1 }\n");
}

#[test]
fn a_misplaced_top_level_token_is_syntax() {
    assert_rendered_like_kotlinc("top-level", "1\n");
}

#[test]
fn a_second_statement_on_the_same_line_is_syntax() {
    assert_rendered_like_kotlinc(
        "same-line-keyword",
        "fun f(x: Int) {\n    val a = x val b = 1\n}\n",
    );
    assert_rendered_like_kotlinc(
        "same-line-after-local-function",
        "fun f(x: Int) {\n    fun loc() = x; loc()\n}\n",
    );
    assert_rendered_like_kotlinc(
        "same-line-in-lambda",
        "fun f(x: Int) = run { fun loc() = x; loc() }\n",
    );
}

#[test]
fn a_missing_expression_is_syntax() {
    assert_syntax_errors_like_kotlinc("missing-expression", "val x = if (true) 1 else\n", true);
}

#[test]
fn literal_spacing_uses_the_reference_compilers_syntax_rules() {
    use krusty::kotlin_version::KotlinVersion;

    let source = r#"fun result() = if (true) "a" else"b"
fun loops() {
    for (c in"abc") { print(c) }
    for (c in'a'..'z') { print(c) }
}
fun permitted(): String {
    val a = if (true) "a" else/*separator*/ "b"
    return when(a) { else ->"OK" }
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("LiteralSpacing.kt", source)],
        &[],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    let locations = common::for_reference(&[
        (KotlinVersion::V2_4_21, &[][..]),
        (KotlinVersion::V2_5_0, &[(1, 30), (3, 12), (4, 12)][..]),
    ]);
    let code = i32::from(!locations.is_empty());
    assert_eq!(
        (result.krusty_code, result.reference_code),
        (code, code),
        "krusty: {}\nkotlinc: {}",
        result.krusty_stderr,
        result.reference_stderr
    );
    let expected: Vec<_> = locations
        .iter()
        .map(|&(line, column)| common::CompilerError {
            file: "LiteralSpacing.kt".into(),
            line,
            column,
            message: "[TRAILING_WHITESPACE_REQUIRED] At least one trailing whitespace is required."
                .into(),
        })
        .collect();
    assert_eq!(common::compiler_errors(&result.reference_stderr), expected);
    assert_eq!(common::compiler_errors(&result.krusty_stderr), expected);
}
