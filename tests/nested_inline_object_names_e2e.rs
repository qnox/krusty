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
