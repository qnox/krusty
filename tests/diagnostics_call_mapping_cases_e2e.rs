//! Exact argument mapping and overload diagnostic cases against kotlinc.

use super::common;
use super::diagnostics_parity_support::{assert_error_parity, complete_errors};

#[test]
fn argument_mapping_and_overload_errors_match_kotlinc_exactly() {
    let cases = [
        "fun <T> f(x: T, y: Int = 1): T = x\nfun g(): Int = f(1, 2, 3)",
        "fun f(x: Int): Int = x\nfun f(x: String): Int = 0\nfun g(): Int = f(1, 2)",
        "fun f(x: Int = 1): Int = x\nfun g(): Int = f(1, 2)",
        "fun f(a: Int = 0, b: String): String = b\nfun g(): String = f(a = 1)",
        "fun f(`a`: Int = 0, b: String): String = b\nfun g(): String = f(`a` = 1)",
        "fun f(a: Int, b: String): String = b\nfun g(): String = f(a = 1, c = 2, b = \"ok\")",
        "fun f(a: Int, b: String): String = b\nfun g(): String = f(a = 1, a = 2, b = \"ok\")",
        "fun f(a: Int = 0, b: String, vararg x: Int): Int = 0\nfun g(): Int = f()",
        "fun g(): Int {\nfun f(x: Int): Int = x\nreturn f()\n}",
        "fun g(): Int {\nfun f(x: Int): Int = x\nreturn f(1, 2)\n}",
        "fun g(): Int {\nfun choose(a: Int): Int = a\nfun choose(a: String, b: String, c: String): Int = 0\nreturn choose(1, 2)\n}",
        "class C { fun f(x: Int): Int = x }\nfun g(c: C): Int = c.f()",
        "class C { fun f(x: Int): Int = x }\nfun g(c: C): Int = c.f(1, 2)",
        "class C { fun f(x: Int = 1): Int = x }\nfun g(c: C): Int = c.f(1, 2)",
        "class C { fun <T> choose(a: T): T = a; fun <T> choose(a: T, b: T): T = a }\nfun g(c: C): Int = c.choose(1, 2, 3)",
        "class C { fun choose(a: Int): Int = a; fun choose(a: String, b: String, c: String): Int = 0 }\nfun g(c: C): Int = c.choose(1, 2)",
        "open class Base { fun <T> choose(a: T): T = a }\nclass Child : Base()\nfun g(c: Child): Int = c.choose(1, 2)",
        "class C(val x: Int)\nfun g(): C = C()",
        "class C(val x: Int)\nfun g(): C = C(1, 2)",
        "class C(val x: Int = 1)\nfun g(): C = C(1, 2)",
        "class C(val a: Int) { constructor(a: String, b: String, c: String) : this(0) }\nfun g(): C = C(1, 2)",
        "fun f(vararg x: Int): Int = x.size\nfun g(): Int = f(\"no\")",
        "fun f(a: Int) = a\nfun t() { f(1)\n { println() } }",
        "fun g(b: () -> Unit) { b() }\nfun u() { g { }\n { println() } }",
        "fun f(x: Int = \"no\"): Int = x",
        // A constructor whose arguments map but mismatch outranks a same-named factory that the
        // arguments cannot be mapped onto, from source and from the stdlib alike.
        "class Box<T>(val a: Array<T>)\nfun <T> Box(size: Int, init: (Int) -> T): Box<T> = TODO()\nfun g() = Box<String>(3)",
        "class C(val a: String) { constructor(a: String, b: Int) : this(a) }\nfun C(x: Int, y: Int, z: Int): C = TODO()\nfun g() = C(1)",
        "@file:OptIn(kotlin.concurrent.atomics.ExperimentalAtomicApi::class)\nimport kotlin.concurrent.atomics.AtomicArray\nfun g() = AtomicArray<String>(3)",
    ];
    assert_error_parity(&cases);
}

#[test]
fn inapplicable_function_value_diagnostics_match_kotlinc_completely() {
    let cases = [
        "fun f(n: Int, label: (String) -> Unit) { label(n) }",
        "fun label(x: Boolean) {}\nfun f(n: Int, label: (String) -> Unit) { label(n) }",
        "class R { fun label(x: Boolean) {} }\nfun f(n: Int, label: (String) -> Unit) { with(R()) { label(n) } }",
        "fun label(x: Boolean): String = x.toString()\nfun f(label: (Int) -> String): String = label(\"x\")",
        "fun label(x: Boolean, y: Boolean): String = \"\"\nfun f(label: (Int) -> String): String = label(\"x\")",
        "class R { fun label(x: Boolean, y: Boolean) {} }\nfun f(label: (Int) -> String): String = with(R()) { label(\"x\") }",
        "fun f(label: (Int) -> String): String {\nfun label(x: Boolean): String = \"b\"\nreturn label(\"x\")\n}",
        "fun label(x: Boolean, y: Int = 1): String = \"\"\nfun f(n: Int, label: (String) -> Unit): Unit = label(n)",
        "class label(val x: Boolean)\nfun f(label: (Int) -> String): String = label(\"x\")",
        "class label(val x: Boolean, val y: Boolean)\nfun f(label: (Int) -> String): String = label(\"x\")",
        "fun f(label: (String, String) -> Unit) {\nfun <T> label(x: T, y: Boolean) {}\nlabel(1, \"bad\")\n}",
        "fun f(label: (String, String) -> Unit) {\nfun label(x: Int, y: Boolean) {}\nlabel(1, \"bad\")\n}",
        "fun <T> label(x: Boolean) {}\nfun f(label: (Int) -> String): String = label(\"x\")",
        "class label<T>(val x: Boolean)\nfun f(label: (Int) -> String): String = label(\"x\")",
    ];
    let stdlib = common::stdlib_jar();
    for (index, source) in cases.iter().enumerate() {
        let file = format!("lexical_value_{index}.kt");
        let result = common::compiler_diagnostics(
            &[(file.as_str(), *source)],
            std::slice::from_ref(&stdlib),
        );
        assert_ne!(result.reference_code, 0, "reference accepted {source:?}");
        assert_ne!(result.krusty_code, 0, "krusty accepted {source:?}");
        let mut observed = complete_errors(&result.krusty_stderr, true);
        observed.extend(complete_errors(&result.krusty_stdout, false));
        let expected = complete_errors(&result.reference_stderr, true);
        assert!(
            !expected.is_empty(),
            "reference emitted no errors for {source:?}"
        );
        assert_eq!(
            observed, expected,
            "complete diagnostic mismatch for {source:?}"
        );
    }
}

#[test]
fn inapplicable_function_value_programs_return_ok() {
    let programs = [
        (
            "inapplicable_function_value_probe",
            include_str!("box_regressions/inapplicableFunctionValueProbeKeepsFlowState.kt"),
        ),
        (
            "inapplicable_function_value_later_level",
            include_str!("box_regressions/inapplicableFunctionValueYieldsToLaterCallLevel.kt"),
        ),
        (
            "inapplicable_function_value_constructor",
            include_str!("box_regressions/inapplicableFunctionValueYieldsToConstructor.kt"),
        ),
    ];
    for (stem, source) in programs {
        common::expect_box_ok_with_stdlib(source, stem);
    }
}

#[test]
fn a_dependency_function_type_and_default_keep_the_complete_candidate_header() {
    let library = common::compile_lib(
        "deferred-function-default-peer",
        "package dependency\nfun label(x: () -> Boolean, y: Int = 1): String = \"\"\n",
    )
    .expect("compile complete function-type/default dependency");
    let source = "import dependency.label\nfun f(label: (Int) -> String): String = label(\"x\")\n";
    let result = common::compiler_diagnostics(
        &[("lexical_function_default_dependency.kt", source)],
        &[library, common::stdlib_jar()],
    );
    assert_ne!(result.reference_code, 0, "reference accepted {source:?}");
    assert_ne!(result.krusty_code, 0, "krusty accepted {source:?}");
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    assert!(!expected.is_empty(), "reference emitted no errors");
    assert_eq!(
        observed, expected,
        "complete dependency candidate diagnostic"
    );
}

#[test]
fn rejected_function_value_candidates_keep_the_most_specific_diagnostic_owner() {
    let cases = [
        "fun f(label: (Any, String) -> Unit) {\nfun label(x: Int, y: String) {}\nlabel(\"bad\", 1)\n}",
        "fun f(label: (String, String) -> Unit) {\nfun label(x: Any, y: String) {}\nlabel(1, 2)\n}",
    ];
    assert_error_parity(&cases);
}

#[test]
fn rejected_source_constructors_keep_declaration_genericity_and_complete_mapping() {
    let cases = [
        "class label<T>(val x: T, val y: Boolean)\nfun f(label: (String, String) -> Unit) { label(1, \"bad\") }",
        "class label(val x: Boolean, val y: Boolean = true)\nfun f(label: (Int) -> Unit) { label(\"bad\") }",
        "class label(val x: Boolean, val y: Boolean)\nfun f(label: (Int, Int) -> Unit) { label(\"bad\", \"bad\") }",
    ];
    assert_error_parity(&cases);
}

// PLATFORM-SPECIFIC: the consumer imports the official JVM producer's classfiles.
#[test]
fn rejected_provider_constructors_keep_declaration_genericity_and_complete_mapping() {
    let library = common::compile_libs_build(
        "deferred-provider-specificity",
        &[(
            "Library.kt",
            "package provider\nclass label<T>(val x: T, val y: Boolean)\nclass pair(val x: Boolean, val y: Boolean)\n",
        )],
    )
    .expect("build complete provider declaration library");
    let classpath = [
        library
            .reference_out()
            .expect("official provider library")
            .to_path_buf(),
        common::stdlib_jar(),
    ];
    let cases = [
        "import provider.label\nfun f(label: (String, String) -> Unit) { label(1, \"bad\") }",
        "import provider.pair\nfun f(pair: (Int, Int) -> Unit) { pair(\"bad\", \"bad\") }",
    ];
    for (index, source) in cases.iter().enumerate() {
        let file = format!("provider_specificity_{index}.kt");
        let result = common::compiler_diagnostics(&[(file.as_str(), *source)], &classpath);
        assert_ne!(result.reference_code, 0, "reference accepted {source:?}");
        assert_ne!(result.krusty_code, 0, "product accepted {source:?}");
        let mut observed = complete_errors(&result.krusty_stderr, true);
        observed.extend(complete_errors(&result.krusty_stdout, false));
        let expected = complete_errors(&result.reference_stderr, true);
        assert!(!expected.is_empty(), "reference emitted no errors");
        assert_eq!(observed, expected, "complete provider diagnostic");
    }
}

#[test]
fn a_rejected_call_reports_the_mapped_candidate_of_a_farther_scope_tower_level() {
    let library = "package lib\nfun g(a: String, b: String): Int = 1\n";
    // The explicitly imported `g` cannot map `g(1.0)` at all, so the current-package `g`, whose
    // argument maps but mismatches, owns the diagnostic alone.
    let main = "package app\nimport lib.g\nclass Buf(val n: Int)\n\
                fun g(b: Buf): Int = 2\nfun h(): Int = g(1.0)\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("lib.kt", library), ("main.kt", main)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.reference_code, 0, "reference accepted the program");
    assert_ne!(result.krusty_code, 0, "krusty accepted the program");
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    assert_eq!(expected.len(), 1, "reference errors: {expected:?}");
    assert_eq!(observed, expected, "complete diagnostic mismatch");
}
