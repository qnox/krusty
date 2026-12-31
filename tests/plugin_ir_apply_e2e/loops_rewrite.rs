//! A plugin that rewrites a function with loops and jumps out of them.

use super::*;

/// A rewritten body loops and jumps as the written one did.
#[test]
fn plugin_rewrites_a_function_with_loops() {
    let sources = [(
        "Main",
        "package test\n\
         fun probe(): String {\n    var rewritten = 1\n    \
         var count = 0\n    var seen = 0\n    \
         outer@ while (count < 5) {\n        count = count + 1\n        \
         do {\n            val last = count\n            \
         if (last == 2) continue@outer\n            \
         if (last == 4) break@outer\n            \
         seen = seen + last\n        } while (last < 0)\n    }\n    \
         var nested = 0\n    \
         again@ do {\n        do {\n            nested = nested + 1\n            \
         if (nested == 3) break@again\n        } while (nested < 10)\n        \
         nested = nested + 100\n    } while (nested < 1000)\n    \
         return \"$seen|$count|$nested|$rewritten\"\n}\n\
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
        Some("4|4|3|2")
    );
}
