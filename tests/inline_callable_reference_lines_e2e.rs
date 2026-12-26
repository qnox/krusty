//! Callable references passed to inline functions evaluate their bound receiver with its
//! source line and let their adapted body mark lines from its own checked IR positions.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn inline_callable_reference_lines_match_kotlinc() {
    assert_module_matches_kotlinc(&[
        (
            "Lib.kt",
            "inline fun runVoid(x: () -> Unit): String {\n\
             \x20   x()\n\
             \x20   return \"OK\"\n\
             }\n\
             \n\
             inline fun runStr(x: () -> String): String = x()\n\
             \n\
             inline fun runPair(x: (Int, Int) -> Int): Int = x(120, 3)\n",
        ),
        (
            "Main.kt",
            "fun String.id(s: String = this, vararg xs: Int): String = s\n\
             \n\
             fun emptyVarargAndDefault(vararg l: Long, s: String = \"OK\"): String =\n\
             \x20   if (l.isEmpty()) s else \"Fail\"\n\
             \n\
             fun takeVararg(vararg x: Int): Int = x.sum()\n\
             \n\
             fun withDefault(x: Int = 1): String = if (x == 1) \"OK\" else \"Fail\"\n\
             \n\
             fun testBoundAdapted(): String = runVoid(\"Fail\"::id)\n\
             \n\
             fun testBoundLocalExtension(): String {\n\
             \x20   val result = \"OK\"\n\
             \x20   fun Any.f(): String = result\n\
             \x20   return runStr(\"Fail\"::f)\n\
             }\n\
             \n\
             fun testOmittedVarargAndDefault(): String = runStr(::emptyVarargAndDefault)\n\
             \n\
             fun testVarargAndPlainDefault(): String {\n\
             \x20   val sum = runPair(::takeVararg)\n\
             \x20   if (sum != 123) return \"Fail\"\n\
             \x20   return runStr(::withDefault)\n\
             }\n\
             \n\
             fun box(): String {\n\
             \x20   if (testBoundAdapted() != \"OK\") return \"Fail1\"\n\
             \x20   if (testBoundLocalExtension() != \"OK\") return \"Fail2\"\n\
             \x20   if (testOmittedVarargAndDefault() != \"OK\") return \"Fail3\"\n\
             \x20   return testVarargAndPlainDefault()\n\
             }\n",
        ),
    ]);
}
