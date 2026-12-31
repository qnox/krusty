//! A plugin that rewrites a function discarding the values of its effects.

use super::*;

/// A rewritten body still runs the effects whose values it discards.
#[test]
fn plugin_rewrites_a_function_discarding_results() {
    let sources = [(
        "Main",
        "package test\n\
         fun probe(flag: Boolean): String {\n    val rewritten = 1\n    \
         val log = StringBuilder()\n    log.append(\"a\")\n    \
         if (flag) {\n        log.append(\"b\")\n    }\n    \
         when (rewritten) {\n        2 -> log.append(\"c\")\n    }\n    \
         try {\n        log.append(\"d\")\n    } finally {\n        log.append(\"e\")\n    }\n    \
         return \"$log|$rewritten\"\n}\n\
         fun box(): String = probe(true)\n",
    )];
    let paths = vec!["Main.kt".to_string()];
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        let body = out.files[0].functions[0]
            .body
            .as_mut()
            .expect("probe's body");
        let Some(StatementIr::Variable(rewritten)) = body.statements.first_mut() else {
            panic!("probe declares a variable first: {:?}", body.statements);
        };
        rewritten.initializer = Some(expr(ExpressionKind::Constant(Constant::Int(2))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
    assert_eq!(
        run_box(&report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some("abcde|2")
    );
}
