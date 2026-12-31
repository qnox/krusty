//! A plugin that rewrites a function holding an exhaustive `when` without an `else`.

use super::*;

/// Replaces the constant 1 with 10 in every branch result under `expression`.
fn replace_one(expression: &mut ExpressionIr) {
    match &mut expression.kind {
        ExpressionKind::Constant(Constant::Int(value)) if *value == 1 => *value = 10,
        ExpressionKind::Return(inner) => replace_one(inner),
        ExpressionKind::Block(block) => {
            for statement in &mut block.statements {
                if let StatementIr::Expression(inner) = statement {
                    replace_one(inner);
                }
            }
        }
        ExpressionKind::When(when) => {
            for branch in &mut when.branches {
                replace_one(&mut branch.result);
            }
        }
        _ => {}
    }
}

/// Rewrites `pick`, compiled under `directives` so that its `when` fails by calling `failure`,
/// and runs it.
fn rewrite_pick(directives: &str, failure: &str) {
    let text = format!(
        "{directives}package test\n\
         fun pick(flag: Boolean): Int = when (flag) {{\n    true -> 1\n    false -> 0\n}}\n\
         fun box(): String = \"${{pick(true)}}|${{pick(false)}}\"\n"
    );
    let sources = [("Main", text.as_str())];
    let paths = vec!["Main.kt".to_string()];
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        assert!(format!("{input:?}").contains(&format!("\"{failure}\"")));
        let mut out = input.clone();
        let body = out.files[0].functions[0]
            .body
            .as_mut()
            .expect("pick's body");
        for statement in &mut body.statements {
            if let StatementIr::Expression(expression) = statement {
                replace_one(expression);
            }
        }
        assert_ne!(&out, input, "the plugin must rewrite `pick`");
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
    assert_eq!(
        run_box(&report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some("10|0")
    );
}

/// The rewritten body still carries the failing `else` kotlinc adds, a call of the standard
/// library's function that takes the subject.
#[test]
fn plugin_rewrites_a_function_with_an_exhaustive_when() {
    rewrite_pick("", "throwNoWhenBranchMatchedException");
}

/// Without that language feature the `else` is kotlinc's `noWhenBranchMatchedException()`, which
/// compiles back to the failure of the exhaustive `when` it stands for.
#[test]
fn plugin_rewrites_an_exhaustive_when_that_fails_without_its_subject() {
    rewrite_pick(
        "// LANGUAGE: -NoWhenBranchMatchedExceptionWithMessage\n",
        "noWhenBranchMatchedException",
    );
}
