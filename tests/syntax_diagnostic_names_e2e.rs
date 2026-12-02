//! A lexer or parser error is kotlinc's `SYNTAX`: every grammar error carries that name, so the
//! ledger and `-Xrender-internal-diagnostic-names` identify it as kotlinc does.

fn reported(source: &str) -> Vec<(String, String)> {
    let mut diagnostics = krusty::diag::DiagSink::new();
    let _ = krusty::frontend::analyze_source_standalone(source, &mut diagnostics);
    diagnostics
        .diags
        .iter()
        .map(|d| {
            (
                d.name
                    .map_or("<unnamed>".to_string(), |n| n.as_str().to_string()),
                d.msg.clone(),
            )
        })
        .collect()
}

fn syntax(message: &str) -> (String, String) {
    ("SYNTAX".to_string(), message.to_string())
}

#[test]
fn a_missing_expression_is_syntax() {
    assert_eq!(
        reported("fun f() = \n"),
        vec![syntax("expected an expression")]
    );
}

#[test]
fn a_misplaced_member_is_syntax() {
    assert_eq!(
        reported("class A { 1 }\n"),
        vec![syntax("expected a class member declaration")]
    );
}

#[test]
fn a_misplaced_top_level_token_is_syntax() {
    assert_eq!(
        reported("1\n"),
        vec![syntax("expected a top-level declaration")]
    );
}

#[test]
fn an_unclosed_comment_is_syntax() {
    assert_eq!(
        reported("/* abc\n"),
        vec![syntax("syntax error: Unclosed comment.")]
    );
}
