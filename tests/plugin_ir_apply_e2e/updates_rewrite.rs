//! A plugin that rewrites a function with increments and augmented assignments of locals.

use super::*;

/// A rewritten body updates its variables as the written one did.
#[test]
fn plugin_rewrites_a_function_with_updates() {
    let sources = [(
        "Main",
        "package test\n\
         class Money(val cents: Int) {\n    \
         operator fun inc(): Money = Money(cents + 1)\n    \
         operator fun plus(other: Money): Money = Money(cents + other.cents)\n}\n\
         class Bag {\n    var size = 0\n    \
         operator fun plusAssign(amount: Int) {\n        size = size + amount\n    }\n}\n\
         fun probe(start: Money, bag: Bag): String {\n    var rewritten = 1\n    \
         var count = 10\n    val after = count++\n    val before = ++count\n    \
         count--\n    count += 5\n    count *= 2\n    count %= 7\n    \
         var money = start\n    val old = money++\n    money += old\n    bag += count\n    \
         return \"$after|$before|$count|${money.cents}|${old.cents}|${bag.size}|$rewritten\"\n}\n\
         fun box(): String = probe(Money(3), Bag())\n",
    )];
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
        run_box(&report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some("10|12|4|7|3|4|2")
    );
}
