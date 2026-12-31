//! A plugin that rewrites a function testing and casting the result of a `Unit` call.

use super::*;

/// A type operator needs `Unit` as a value where its operand is a call that leaves none.
#[test]
fn plugin_rewrites_a_function_with_type_operators_over_a_unit_call() {
    let sources = [(
        "Main",
        "package test\n\
         fun unit() {}\n\
         fun probe(): String {\n    val rewritten = 1\n    \
         return \"${unit() is Any}|${unit() !is String}|${unit() as Any}|${unit() as? Any}|$rewritten\"\n}\n\
         fun box(): String = probe()\n",
    )];
    let paths = vec!["Main.kt".to_string()];
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        let body = out.files[0].functions[1]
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
        Some("true|true|kotlin.Unit|kotlin.Unit|2")
    );
}

/// A rewritten body reads back the flexible types of the Java values it holds.
#[test]
fn plugin_rewrites_a_function_holding_java_platform_types() {
    let sources = [(
        "Main",
        "package test\n\
         fun probe(): String {\n    val rewritten = 1\n    \
         val reversed = java.lang.StringBuilder(\"ab\").reverse()\n    \
         val keys = java.util.Properties().stringPropertyNames()\n    \
         return \"$reversed|$keys|$rewritten\"\n}\n\
         fun box(): String = probe()\n",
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
        Some("ba|[]|2")
    );
}

/// A rewritten body calls a Java static method again, which its class names without a receiver.
#[test]
fn plugin_rewrites_a_function_calling_a_java_static_method() {
    let sources = [(
        "Main",
        "package test\n\
         fun probe(): String {\n    val rewritten = 1\n    \
         return \"${Math.max(3, 4)}|$rewritten\"\n}\n\
         fun box(): String = probe()\n",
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
        Some("4|2")
    );
}
