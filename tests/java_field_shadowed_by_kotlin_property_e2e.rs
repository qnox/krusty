//! A Java field a Kotlin property of the same name hides is not selectable without
//! `ProperFieldAccessGenerationForFieldAccessShadowedByKotlinProperty` (KT-56386): kotlinc reports
//! every variable access that resolves to the field, however the access is written.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

fn clash_message(property: &str) -> String {
    format!(
        "this variable access is resolved to Java field, but it is clashed with Kotlin property \
         '{property}' with backing field which leads to the incorrect bytecode generation and \
         failure at runtime. So such calls are prohibited until corresponding bug will be fixed. \
         See https://youtrack.jetbrains.com/issue/KT-56386 for more details."
    )
}

fn expected(property: &str, positions: &[(usize, usize)]) -> Vec<ObservedError> {
    positions
        .iter()
        .map(|&(line, column)| ObservedError {
            file: "Main.kt".to_string(),
            line,
            column,
            message: clash_message(property),
        })
        .collect()
}

fn assert_clash(java: &[(&str, &str)], kotlin: &str, property: &str, positions: &[(usize, usize)]) {
    let mut sources = java.to_vec();
    sources.push(("Main.kt", kotlin));
    let result = common::compiler_diagnostics(&sources, &[]);
    let expected = expected(property, positions);
    assert_eq!(
        errors(&result.reference_stderr),
        expected,
        "kotlinc's diagnostics"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, expected, "krusty's diagnostics");
    assert_ne!(result.krusty_code, 0, "krusty accepted the clash");
}

const BASE: (&str, &str) = (
    "BaseJava.java",
    "public class BaseJava {\n    public String a = \"OK\";\n}\n",
);

#[test]
fn a_read_write_and_reference_through_a_receiver_are_reported() {
    assert_clash(
        &[BASE],
        "class Derived : BaseJava() {\n\
         \x20   private val a = \"FAIL\"\n\
         }\n\
         \n\
         fun box(): String {\n\
         \x20   val d = Derived()\n\
         \x20   val first = d.a\n\
         \x20   d.a = \"12\"\n\
         \x20   return d::a.get() + first\n\
         }\n",
        "val a: String",
        &[(7, 19), (8, 7), (9, 15)],
    );
}

#[test]
fn a_smart_cast_and_a_type_parameter_receiver_are_reported() {
    assert_clash(
        &[BASE],
        "open class Derived : BaseJava() {\n\
         \x20   private val a = \"FAIL\"\n\
         }\n\
         \n\
         fun <T : Derived> typed(t: T): String = t.a\n\
         \n\
         fun smart(j: Any): String {\n\
         \x20   if (j is Derived) return j.a\n\
         \x20   return \"\"\n\
         }\n",
        "val a: String",
        &[(5, 43), (8, 32)],
    );
}

#[test]
fn a_super_access_is_reported() {
    assert_clash(
        &[BASE],
        "open class Mid : BaseJava() {\n\
         \x20   private var a: String = \"FAIL\"\n\
         }\n\
         \n\
         class Some : Mid() {\n\
         \x20   fun soo(): String {\n\
         \x20       super<Mid>.a = \"K\"\n\
         \x20       return super<Mid>.a\n\
         \x20   }\n\
         }\n",
        "var a: String",
        &[(7, 20), (8, 27)],
    );
}

#[test]
fn an_inherited_protected_field_read_and_written_without_a_receiver_is_reported() {
    assert_clash(
        &[(
            "BaseJava.java",
            "public class BaseJava {\n    protected String a = \"\";\n}\n",
        )],
        "open class Intermediate : BaseJava() {\n\
         \x20   private val a = \"FAIL\"\n\
         }\n\
         \n\
         class Derived : Intermediate() {\n\
         \x20   fun foo() = a\n\
         \x20   fun bar() {\n\
         \x20       a = \"OK\"\n\
         \x20   }\n\
         }\n",
        "val a: String",
        &[(6, 17), (8, 9)],
    );
}

#[test]
fn a_primary_constructor_property_shadows_the_field() {
    assert_clash(
        &[BASE],
        "class Derived(private val a: String) : BaseJava()\n\
         \n\
         fun read(d: Derived): String = d.a\n",
        "val a: String",
        &[(3, 34)],
    );
}

/// A Kotlin property with no backing field does not clash with the Java field.
#[test]
fn a_property_without_a_backing_field_does_not_shadow_the_field() {
    let kotlin = "class Derived : BaseJava() {\n\
                  \x20   private val a: String get() = \"computed\"\n\
                  }\n\
                  \n\
                  fun read(d: Derived): String = d.a\n";
    let result = common::compiler_diagnostics(&[BASE, ("Main.kt", kotlin)], &[]);
    assert_eq!(
        errors(&result.reference_stderr),
        Vec::<ObservedError>::new(),
        "kotlinc's diagnostics"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(
        krusty_errors,
        Vec::<ObservedError>::new(),
        "krusty's diagnostics"
    );
}

/// With the feature enabled the access is the field's, as kotlinc compiles it.
#[test]
fn the_enabled_feature_accepts_the_access() {
    let kotlin =
        "// LANGUAGE: +ProperFieldAccessGenerationForFieldAccessShadowedByKotlinProperty\n\
                  class Derived : BaseJava() {\n\
                  \x20   private val a = \"FAIL\"\n\
                  }\n\
                  \n\
                  fun read(d: Derived): String = d.a\n";
    let result = common::compiler_diagnostics_with_reference_args(
        &[BASE, ("Main.kt", kotlin)],
        &[],
        &[
            "-XXLanguage:+ProperFieldAccessGenerationForFieldAccessShadowedByKotlinProperty"
                .to_string(),
        ],
    );
    assert_eq!(
        errors(&result.reference_stderr),
        Vec::<ObservedError>::new(),
        "kotlinc's diagnostics"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(
        krusty_errors,
        Vec::<ObservedError>::new(),
        "krusty's diagnostics"
    );
}
