//! kotlinc keeps the value of an early `return@label` of an inlined lambda on the operand stack and
//! allocates no local for it, so the lambda's locals are numbered as if the result were absent: a
//! local declared after an elvis that returns early reuses the elvis temporary's slot.

use super::common;

#[test]
fn a_local_after_an_early_return_in_an_inlined_suspend_lambda_reuses_the_elvis_temporary() {
    const SRC: &str = r#"class Reader {
    suspend fun list(name: String): List<String> = listOf(name)
}

class Lister {
    suspend fun sizes(names: List<String>, aliases: Map<String, String>, reader: Reader): List<Int> =
        names.mapNotNull { name ->
            val alias = aliases[name] ?: return@mapNotNull null
            val found = reader.list(alias)
            found.size
        }
}
"#;
    assert_identical("Lister.kt", SRC);
}

fn assert_identical(name: &str, source: &str) {
    let classes = common::classes_against_kotlinc_module(&[(name, source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn an_early_return_through_a_finally_keeps_its_result_slot_clear_of_the_finalizer() {
    const SRC: &str = r#"import kotlin.coroutines.*

suspend fun pause(l: String): String = suspendCoroutine { it.resume(l) }

suspend fun h(s: String): Int = s.run {
    try {
        val q = toIntOrNull() ?: return@run 5
        q + pause("a").length
    } finally {
        println("f")
    }
}
"#;
    assert_identical("Finally.kt", SRC);
}

#[test]
fn a_nested_run_over_a_saved_operand_stack_keeps_kotlincs_slots() {
    const SRC: &str = r#"import kotlin.coroutines.*

suspend fun pause(l: String): String = suspendCoroutine { it.resume(l) }

suspend fun b(items: List<String?>): Int {
    var s = 0
    items.forEach { i ->
        val k = i ?: return@forEach
        s += pause(k).run { if (length > 2) return@run 1; 2 }
    }
    return s
}
"#;
    assert_identical("NestedRun.kt", SRC);
}

#[test]
fn a_local_after_an_as_cast_elvis_early_return_matches_kotlinc_slots() {
    const SRC: &str = r#"suspend fun f(xs: List<Any>) = xs.mapNotNull {
    val s = it as? String ?: return@mapNotNull null
    val n = s.length
    n
}
"#;
    assert_identical("AsCastElvis.kt", SRC);
}
