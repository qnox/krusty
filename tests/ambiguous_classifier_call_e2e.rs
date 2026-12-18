//! An ambiguous classifier contributes no constructor candidates to a bare call. When a callable
//! declaration on the scope tower matches, the call resolves cleanly; when nothing matches, kotlinc
//! reports an unresolved reference on the call while keeping classifier ambiguity on type
//! positions.

use super::common;

/// Require krusty's complete errors to be kotlinc's and to read exactly `expected`.
fn assert_errors(sources: &[(&str, &str)], expected: &[&str]) {
    common::assert_error_blocks_match_kotlinc(sources, &[]);
    assert_eq!(common::reference_error_blocks(sources, &[]), expected);
}

#[test]
fn two_star_imported_typealiases_without_function_report_unresolved_reference() {
    let base = ("base.kt", "package base\nclass Target(val msg: String)\n");
    let p1 = ("p1.kt", "package p1\ntypealias Boom = base.Target\n");
    let p2 = ("p2.kt", "package p2\ntypealias Boom = base.Target\n");
    let use_kt = (
        "use.kt",
        "package p3\nimport p1.*\nimport p2.*\nfun test() = Boom(\"hi\")\n",
    );
    assert_errors(
        &[base, p1, p2, use_kt],
        &["use.kt:4:14: unresolved reference 'Boom'."],
    );
}

#[test]
fn two_star_imported_distinct_classes_without_function_report_unresolved_reference() {
    let p1 = ("p1.kt", "package p1\nclass Boom(val a: Int)\n");
    let p2 = ("p2.kt", "package p2\nclass Boom(val a: Int, val b: Int)\n");
    let use_kt = (
        "use.kt",
        "package p3\nimport p1.*\nimport p2.*\nfun test() = Boom(1)\n",
    );
    assert_errors(
        &[p1, p2, use_kt],
        &["use.kt:4:14: unresolved reference 'Boom'."],
    );
}

#[test]
fn inherited_nested_classifiers_without_function_report_unresolved_reference() {
    let test = "\
interface I1 { class Boom }
interface I2 { class Boom }
class C : I1, I2 {
    fun test() = Boom()
}
";
    assert_errors(
        &[("test.kt", test)],
        &["test.kt:4:18: unresolved reference 'Boom'."],
    );
}

#[test]
fn two_star_imported_typealiases_with_top_level_function_only_fail_in_type_position() {
    let base = ("base.kt", "package base\nclass Target(val msg: String)\n");
    let p1 = (
        "p1.kt",
        "package p1\ntypealias Boom = base.Target\nfun Boom(msg: String, n: Int): base.Target = base.Target(\"$msg:$n\")\n",
    );
    let p2 = ("p2.kt", "package p2\ntypealias Boom = base.Target\n");
    let use_kt = (
        "use.kt",
        "package p3\nimport p1.*\nimport p2.*\nfun take(x: Boom): String = x.toString()\nfun make(): base.Target = Boom(\"hi\", 42)\n",
    );
    assert_errors(
        &[base, p1, p2, use_kt],
        &[
            "use.kt:4:13: overload resolution ambiguity between candidates:",
            "| typealias Boom = Target",
            "| typealias Boom = Target",
        ],
    );
}

#[test]
fn two_star_imported_classes_fall_through_to_default_import_constructor_in_call_position() {
    let s1 = ("s1.kt", "package s1\nclass Pair\n");
    let s2 = ("s2.kt", "package s2\nclass Pair\n");
    let use_kt = (
        "use.kt",
        "package p3\nimport s1.*\nimport s2.*\nval pairFirst = Pair(1, 2).first\nfun use(): Int = pairFirst + Pair(3, 4).first\n",
    );
    common::assert_sources_accepted_like_kotlinc(&[s1, s2, use_kt], &[]);
}

#[test]
fn two_star_imported_classes_compete_with_same_named_function_and_default_import_constructor() {
    let s1 = ("s1.kt", "package s1\nclass Pair\n");
    let s2 = ("s2.kt", "package s2\nclass Pair\n");
    let use_kt = (
        "use.kt",
        "package p3\nimport s1.*\nimport s2.*\nfun Pair(x: Int): String = \"fn:$x\"\nval pairFirst = Pair(1, 2).first\nfun use(): String = Pair(1) + \":\" + pairFirst + \":\" + Pair(3, 4).first\n",
    );
    common::assert_sources_accepted_like_kotlinc(&[s1, s2, use_kt], &[]);
}

#[test]
fn two_star_imported_classes_still_fail_in_type_position_even_with_default_import() {
    let s1 = ("s1.kt", "package s1\nclass Pair\n");
    let s2 = ("s2.kt", "package s2\nclass Pair\n");
    let use_kt = (
        "use.kt",
        "package p3\nimport s1.*\nimport s2.*\nfun take(x: Pair): String = x.toString()\n",
    );
    assert_errors(
        &[s1, s2, use_kt],
        &[
            "use.kt:4:13: overload resolution ambiguity between candidates:",
            "| class Pair : Any",
            "| class Pair : Any",
        ],
    );
}

#[test]
fn ambiguous_inherited_nested_classifiers_fall_through_to_top_level_class_in_call_position() {
    let test = "\
package nested
interface I1 { class NestedClass }
interface I2 { class NestedClass }
class NestedClass { fun tag(): String = \"top\" }
class C : I1, I2 {
    fun inferred() = NestedClass().tag()
    fun explicit(): String = NestedClass().tag()
    fun take(x: NestedClass): String = x.tag()
}
";
    common::assert_sources_accepted_like_kotlinc(&[("test.kt", test)], &[]);
}

#[test]
fn two_star_imported_outer_classes_fall_through_to_default_import_for_qualified_nested_call() {
    let kotlin_outer = (
        "kotlin_outer.kt",
        "// ALLOW_KOTLIN_PACKAGE\npackage kotlin\nclass CustomOuter { class Nested { fun ok(): String = \"kotlin\" } }\n",
    );
    let p1 = (
        "p1.kt",
        "package p1\nclass CustomOuter { class Nested { fun ok(): String = \"p1\" } }\n",
    );
    let p2 = (
        "p2.kt",
        "package p2\nclass CustomOuter { class Nested { fun ok(): String = \"p2\" } }\n",
    );
    let use_kt = (
        "use.kt",
        "package use\nimport p1.*\nimport p2.*\nval inferred = CustomOuter.Nested().ok()\nfun explicit(): String = CustomOuter.Nested().ok()\n",
    );
    let args = vec!["-Xallow-kotlin-package".to_string()];
    common::assert_sources_accepted_like_kotlinc(&[kotlin_outer, p1, p2, use_kt], &args);
}

#[test]
fn two_star_imported_outer_classes_still_fail_in_type_position_for_qualified_nested_path() {
    let kotlin_outer = (
        "kotlin_outer.kt",
        "// ALLOW_KOTLIN_PACKAGE\npackage kotlin\nclass CustomOuter { class Nested { fun ok(): String = \"kotlin\" } }\n",
    );
    let p1 = (
        "p1.kt",
        "package p1\nclass CustomOuter { class Nested { fun ok(): String = \"p1\" } }\n",
    );
    let p2 = (
        "p2.kt",
        "package p2\nclass CustomOuter { class Nested { fun ok(): String = \"p2\" } }\n",
    );
    let use_kt = (
        "use.kt",
        "package use\nimport p1.*\nimport p2.*\nfun take(x: CustomOuter.Nested): String = x.toString()\n",
    );
    let args = vec!["-Xallow-kotlin-package".to_string()];
    common::assert_error_blocks_match_kotlinc(&[kotlin_outer, p1, p2, use_kt], &args);
    assert_eq!(
        common::reference_error_blocks(&[kotlin_outer, p1, p2, use_kt], &args),
        &[
            "use.kt:4:13: overload resolution ambiguity between candidates:",
            "| class Nested : Any",
            "| class Nested : Any",
        ]
    );
}

#[test]
fn receiver_root_skips_ambiguous_star_imports_even_with_unique_companion_when_default_matches() {
    let p1 = (
        "p1.kt",
        "package p1\nclass Regex {\n    companion object {\n        fun fromLiteral(s: String): String = \"p1:$s\"\n        fun onlyInP1(): String = \"p1\"\n    }\n}\n",
    );
    let p2 = ("p2.kt", "package p2\nclass Regex\n");
    let use_default = (
        "use.kt",
        "package use\nimport p1.*\nimport p2.*\nfun ok(): String = Regex.fromLiteral(\"x\").pattern\n",
    );
    common::assert_sources_accepted_like_kotlinc(&[p1, p2, use_default], &[]);

    let use_p1_only = (
        "use.kt",
        "package use\nimport p1.*\nimport p2.*\nfun bad(): String = Regex.onlyInP1()\n",
    );
    common::assert_error_blocks_match_kotlinc(&[p1, p2, use_p1_only], &[]);
    assert_eq!(
        common::reference_error_blocks(&[p1, p2, use_p1_only], &[]),
        &["use.kt:4:27: unresolved reference 'onlyInP1'."]
    );
}

#[test]
fn receiver_root_uses_unique_companion_when_no_default_import_matches() {
    let p1 = (
        "p1.kt",
        "package p1\nclass Foo {\n    companion object { fun bar(): String = \"p1\" }\n    class Nested { fun ok(): String = \"p1.nested\" }\n}\n",
    );
    let p2 = (
        "p2.kt",
        "package p2\nclass Foo {\n    class Nested { fun ok(): String = \"p2.nested\" }\n}\n",
    );
    let use_kt = (
        "use.kt",
        "package use\nimport p1.*\nimport p2.*\nfun check(): String = Foo.bar() + \":\" + Foo.Nested().ok()\n",
    );
    common::assert_sources_accepted_like_kotlinc(&[p1, p2, use_kt], &[]);
}
