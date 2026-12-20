//! An anonymous object created by an `inline` function that another `inline` function calls is
//! regenerated once per expansion. kotlinc names the copy made for the inner call as a class of the
//! outer copy, and regenerates the second level of a three-deep chain as well.

use super::common;

const LIB: &str = r#"
package lib

interface Collector {
    fun emit(): String
}

inline fun transform(prefix: String): Collector = object : Collector {
    override fun emit(): String = prefix + "t"
}

inline fun mapped(prefix: String): Collector {
    val inner = transform(prefix)
    return object : Collector {
        override fun emit(): String = inner.emit() + "m"
    }
}

inline fun joined(prefix: String): Collector {
    val inner = mapped(prefix)
    return object : Collector {
        override fun emit(): String = inner.emit() + "j"
    }
}

inline fun lambdaTransform(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = block("t")
}

inline fun lambdaMapped(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = lambdaTransform { block(it) + "l" }.emit() + "m"
}

inline fun lambdaJoined(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = lambdaMapped { block(it) + "x" }.emit() + "j"
}
"#;

const MAIN: &str = r#"
import lib.*

fun viaMapped(): String = mapped("a").emit()

fun viaJoined(): String = joined("b").emit()

fun viaLambdaMapped(): String = lambdaMapped { "c" + it }.emit()

fun viaLambdaJoined(): String = lambdaJoined { "d" + it }.emit()

fun box(): String {
    if (viaMapped() != "atm") return "FAIL mapped: " + viaMapped()
    if (viaJoined() != "btmj") return "FAIL joined: " + viaJoined()
    if (viaLambdaMapped() != "ctlm") return "FAIL lambda: " + viaLambdaMapped()
    if (viaLambdaJoined() != "dtxlmj") return "FAIL lambda joined: " + viaLambdaJoined()
    return "OK"
}
"#;

#[test]
fn nested_regenerated_objects_run_like_the_reference_compiler() {
    let output = common::expect_box_run_against_ref("nested_inline_object_names", LIB, MAIN)
        .expect("reference kotlinc is provisioned");
    assert_eq!(output, "OK");
}

#[test]
fn nested_regenerated_objects_are_the_reference_compilers_classes() {
    let classes = common::classes_against_kotlinc_lib("NestedNames", &[("Lib.kt", LIB)], MAIN)
        .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

/// An object whose property initializer calls another same-module inline function. The callee's
/// compiled body holds the nested object's regeneration, so that callee is compiled first.
const MODULE: &str = r#"
interface Collector {
    fun emit(): String
}

inline fun transform(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = block("t")
}

inline fun mapped(crossinline block: (String) -> String): Collector = object : Collector {
    val inner = transform { block(it) + "l" }

    override fun emit(): String = inner.emit() + "m"
}

fun viaMapped(): String = mapped { "c" + it }.emit()

fun box(): String = if (viaMapped() == "ctlm") "OK" else "FAIL: " + viaMapped()
"#;

#[test]
fn an_object_initialized_with_an_inline_call_of_one_module_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("Module.kt", MODULE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

#[test]
fn an_object_initialized_with_an_inline_call_of_one_module_runs() {
    common::expect_box_ok_with_stdlib(MODULE, "ModuleKt");
}

/// A literal that reads an inline parameter of its enclosing function (`mapped`'s `step`), handed
/// to a nested inline call whose object holds a nested object. The compiled body of each level is
/// regenerated into its caller, the nested object as a class of the copy (`$1$1`).
const SOURCE_CHAIN: &str = r#"
interface Collector<in T> { fun emit(value: T) }
interface Source<out T> { fun collect(collector: Collector<T>) }
inline fun <T, R> Source<T>.transform(crossinline step: Collector<R>.(T) -> Unit): Source<R> = object : Source<R> {
    override fun collect(collector: Collector<R>) {
        this@transform.collect(object : Collector<T> {
            override fun emit(value: T) { collector.step(value) }
        })
    }
}
inline fun <T, R> Source<T>.mapped(crossinline step: (T) -> R): Source<R> = transform { value -> emit(step(value)) }
fun joined(source: Source<List<String>>): Source<String> = source.mapped { it.joinToString(":") }
fun box(): String {
    val src = object : Source<List<String>> { override fun collect(collector: Collector<List<String>>) { collector.emit(listOf("a", "b")) } }
    var r = ""
    joined(src).collect(object : Collector<String> { override fun emit(value: String) { r = value } })
    return if (r == "a:b") "OK" else r
}
"#;

#[test]
fn a_literal_reading_an_inline_parameter_regenerates_like_the_reference_compiler() {
    let classes = common::classes_against_kotlinc_module(&[("SourceChain.kt", SOURCE_CHAIN)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

#[test]
fn a_literal_reading_an_inline_parameter_runs() {
    common::expect_box_ok_with_stdlib(SOURCE_CHAIN, "SourceChainKt");
}
