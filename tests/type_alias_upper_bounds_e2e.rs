//! A type alias written as a type parameter's upper bound bounds it by the alias's expansion.

use super::common;

#[test]
fn an_aliased_upper_bound_is_its_expansion() {
    let source = "\
typealias Strings = List<String>
typealias Counts<K> = Map<K, Int>
typealias Action = (Int) -> Unit
typealias Maybe = String?

fun <T : Strings> first(t: T): String = t.first()
fun <T : Counts<String>> count(t: T): Int? = t[\"a\"]
fun <T : Action> run(t: T) = t(1)
fun <T> constrained(t: T): String where T : Strings = t.first()
fun <T : Strings> unused() {}

class Holder<T : Strings>(val t: T) {
    fun <R : Counts<R>> member() {}
    fun head(): String = t.first()
}

val <T : Strings> T.head: String get() = first()

fun nullable(): Int {
    fun <T : Maybe> local(t: T): Int = t.length
    return local(\"a\")
}

fun <T : Maybe> length(t: T): Int = t.length
";
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Alias.kt", source)],
        &[common::stdlib_jar()],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

/// The declarations whose bounds are accepted emit their signatures and run.
#[test]
fn declarations_with_aliased_upper_bounds_compile_and_run() {
    let source = "\
typealias Strings = List<String>
typealias Counts<K> = Map<K, Int>
typealias Action = (Int) -> Int

fun <T : Strings> first(t: T): String = t.first()
fun <T : Counts<String>> count(t: T): Int = t[\"a\"] ?: 0
fun <T : Action> run(t: T): Int = t(1)
fun <T> constrained(t: T): String where T : Strings = t.first()
fun <T : Action, U : T> chained(t: U) = t(1)

class Holder<T : Strings>(val t: T) {
    fun <R : Counts<String>> member(r: R): Int = count(r)
    fun head(): String = t.first()
}

val <T : Strings> T.head: String get() = first()

fun box(): String {
    val strings = listOf(\"s\")
    val counts = mapOf(\"a\" to 2)
    val increment: Action = { it + 1 }
    fun <T : Strings> local(t: T): String = t.first()
    val holder = Holder(strings)
    val results = listOf(
        first(strings),
        constrained(strings),
        holder.head(),
        strings.head,
        local(strings),
    )
    return if (results.all { it == \"s\" } && count(counts) == 2 &&
        holder.member(counts) == 2 && run(increment) == 2 &&
        chained(increment) == 2
    ) \"OK\" else \"fail\"
}
";
    common::expect_box_ok_with_stdlib(source, "AliasBounds");
}
