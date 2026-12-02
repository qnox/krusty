//! A lexer or parser error is kotlinc's `SYNTAX`: with `-Xrender-internal-diagnostic-names`,
//! krusty prints the same complete, ordered errors as kotlinc, name, message and position.

use std::process::Command;

use super::common;

fn assert_rendered_like_kotlinc(tag: &str, source: &str) {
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
    let reference = common::compiler_errors(&reference_stderr);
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
    let krusty = common::compiler_errors(&String::from_utf8_lossy(&output.stderr));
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
