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
