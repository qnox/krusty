//! A plugin that rewrites a function with increments and augmented assignments of properties.

use super::*;

const PROGRAM: &str = include_str!("../box_regressions/propertyUpdatesInPlace.kt");

/// A rewritten body updates its properties as the written one did.
#[test]
fn plugin_rewrites_a_function_with_property_updates() {
    let sources = [("Main", PROGRAM)];
    let paths = vec!["Main.kt".to_string()];
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        let body = out.files[0]
            .functions
            .iter_mut()
            .find(|function| function.name == "probe")
            .and_then(|function| function.body.as_mut())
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
        run_box(&report.classes, "MainKt", &[stdlib_jar()]).as_deref(),
        Some("6|6|8|11|3|2|2")
    );
}
