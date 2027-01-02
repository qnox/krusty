//! kotlinc's `-Xheader-mode`: no FIR diagnostic is collected. `tests/kotlin_diagnostics_ledger_jvm_conformance.rs` compares the whole
//! `headerMode/*` corpus with kotlinc; these pin the rule on one program, against kotlinc.

use super::common;

const PROGRAM: &str = "open class E\nclass F : E {\n}\n";

/// Both compilers' errors for `program`, which must be the same. krusty reads the mode from the
/// `// HEADER_MODE` directive; kotlinc receives `-Xheader-mode` when `header_mode` is set.
fn errors_of(program: &str, header_mode: bool) -> Vec<String> {
    let directive = if header_mode { "// HEADER_MODE\n" } else { "" };
    let source = format!("{directive}{program}");
    let reference_args: &[String] = if header_mode {
        &["-Xheader-mode".to_string()]
    } else {
        &[]
    };
    let result = common::compiler_diagnostics_with_reference_args(
        &[("HeaderMode.kt", &source)],
        &[common::stdlib_jar()],
        reference_args,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = common::compiler_errors(&krusty_output);
    let kotlinc = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty, kotlinc, "krusty output:\n{krusty_output}");
    kotlinc
        .iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect()
}

fn errors(header_mode: bool) -> Vec<String> {
    errors_of(PROGRAM, header_mode)
}

#[test]
fn an_ordinary_compilation_reports_the_checker_diagnostic() {
    assert_eq!(
        errors(false),
        ["2:11: this type has a constructor, so it must be initialized here."]
    );
}

#[test]
fn header_mode_collects_no_fir_diagnostic() {
    assert_eq!(errors(true), Vec::<String>::new());
}

/// A body is left out, so what it would report is not hidden but never produced: the declarations
/// still compile, as in kotlinc.
#[test]
fn a_function_body_with_an_unresolved_call_is_left_out() {
    assert_eq!(
        errors_of("fun a() { missing() }\n", true),
        Vec::<String>::new()
    );
}

#[test]
fn an_init_block_with_an_unresolved_call_is_left_out() {
    assert_eq!(
        errors_of("class K { init { zip() } }\n", true),
        Vec::<String>::new()
    );
}

#[test]
fn a_property_with_a_block_getter_and_setter_compiles_in_header_mode() {
    assert_eq!(
        errors_of(
            "class C {\n    var p: Int = 1\n        get() { return field }\n        set(v) { field = v }\n}\n",
            true
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_typed_block_function_with_parameters_compiles_in_header_mode() {
    assert_eq!(
        errors_of("fun h(s: String): Int { missing() }\n", true),
        Vec::<String>::new()
    );
}

#[test]
fn a_secondary_constructor_block_with_an_unresolved_call_is_left_out() {
    assert_eq!(
        errors_of("class K { constructor() { missing() } }\n", true),
        Vec::<String>::new()
    );
}

#[test]
fn an_enum_entry_method_block_with_an_unresolved_call_is_left_out() {
    assert_eq!(
        errors_of(
            "enum class E { A { override fun f() { missing() } }; abstract fun f() }\n",
            true
        ),
        Vec::<String>::new()
    );
}

#[test]
fn typed_expression_functions_and_getters_are_left_out() {
    assert_eq!(
        errors_of(
            "fun f(): Int = missing()\nval g: Int get() = missing()\n",
            true
        ),
        Vec::<String>::new()
    );
}

#[test]
fn typed_property_initializers_are_left_out() {
    assert_eq!(
        errors_of(
            "val x: Int = missing()\nval y: Int = missing2()\nclass P { val a: Int = missing(); val b: Int = missing2() }\n",
            true
        ),
        Vec::<String>::new()
    );
}

#[test]
fn default_argument_expressions_are_left_out() {
    assert_eq!(
        errors_of(
            "class D(val a: Int = missing()) {\n    constructor(x: String, y: Int = missing()) : this(y) { missing() }\n    fun q(b: Int = zip()) { }\n}\n",
            true
        ),
        Vec::<String>::new()
    );
}

/// The JVM backend's check over declarations still runs: two functions share one signature and
/// each is reported.
#[test]
fn a_jvm_declaration_clash_is_still_reported() {
    assert_eq!(
        errors_of("fun two(): Int = 1\nfun two(): Int = 2\n", true),
        [
            "2:1: platform declaration clash: The following declarations have the same JVM signature (two()I):",
            "3:1: platform declaration clash: The following declarations have the same JVM signature (two()I):",
        ]
    );
}
