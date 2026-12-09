//! A `this(...)` or `super(...)` delegation whose arguments map onto no constructor reports the
//! argument-mapping failure at the delegation, as kotlinc does for any call.

use super::common;
use super::diagnostics_parity_support::complete_errors;

fn matches_kotlinc(file: &str, source: &str) {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(&[(file, source)], std::slice::from_ref(&stdlib));
    assert_ne!(result.reference_code, 0, "kotlinc accepted the delegation");
    assert_ne!(result.krusty_code, 0, "krusty accepted the delegation");
    let observed = complete_errors(&result.krusty_stderr, true);
    let expected = complete_errors(&result.reference_stderr, true);
    assert!(
        !expected.is_empty(),
        "kotlinc reported no error:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        observed, expected,
        "diagnostics differ from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}

#[test]
fn a_missing_constructor_delegation_argument_matches_kotlinc() {
    matches_kotlinc(
        "Delegation.kt",
        "\
class Box {
    constructor(x: Int) : this()
}

open class Base(val item: Int)
class Child : Base {
    constructor(item: Int) : super()
}
",
    );
}

#[test]
fn an_excess_constructor_delegation_argument_matches_kotlinc() {
    matches_kotlinc(
        "Excess.kt",
        "\
class Box {
    constructor(x: Int) : this(1, 2)
}

open class Base(val x: Int)
class Child : Base {
    constructor() : super(1, 2)
}
",
    );
}

#[test]
fn a_repeated_or_unknown_named_super_argument_matches_kotlinc() {
    matches_kotlinc(
        "Named.kt",
        "\
open class Base(val x: Int)
class Child : Base {
    constructor() : super(x = 1, x = 2)
}
class Other : Base {
    constructor() : super(y = 1)
}
",
    );
}

#[test]
fn a_delegation_argument_type_mismatch_matches_kotlinc() {
    matches_kotlinc(
        "Mismatch.kt",
        "\
class Box {
    constructor(x: Int) : this(\"a\")
}

open class Base(val item: Int)
class Child : Base {
    constructor() : super(\"a\")
}
",
    );
}

#[test]
fn an_arity_failure_beside_one_type_mismatch_reports_the_mismatch() {
    matches_kotlinc(
        "ArityBesideMismatch.kt",
        "\
class Box(val x: String) {
    constructor(a: Int, b: Int) : this(1)
}
",
    );
}

#[test]
fn type_mismatches_omit_the_constructor_that_never_mapped() {
    matches_kotlinc(
        "Mismatches.kt",
        "\
class Box(val x: String) {
    constructor(flag: Boolean) : this(flag.toString())
    constructor(a: Int, b: Int) : this(1)
}
",
    );
}

#[test]
fn hidden_constructor_overloads_do_not_participate_in_delegation() {
    let source = r#"
class Self(val value: Any) {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    constructor(other: String) : this(other)
}

open class Base {
    val source: String
    constructor(value: Any) { source = "any" }
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    constructor(value: String) { source = "hidden" }
}

class Child : Base {
    constructor() : super("OK")
}

fun box(): String = if (Child().source == "any") "OK" else "hidden"
"#;
    let result = common::compiler_diagnostics(
        &[("HiddenConstructors.kt", source)],
        &[common::stdlib_jar()],
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(
        result.krusty_code, result.reference_code,
        "{}",
        result.krusty_stderr
    );
    assert_eq!(
        complete_errors(&result.krusty_stderr, true),
        complete_errors(&result.reference_stderr, true),
    );
    // `String` is a subtype of `Any` and both bodies type-check, so an empty diagnostic list does
    // not show which constructor `super("OK")` selected. The hidden one records "hidden".
    common::expect_box_same_as_kotlinc(source, "HiddenConstructorDelegation");
}
