//! A `TYPE_USE` nullability qualifier on a type written inside a Java member type fixes that
//! argument's nullability: `Holder<@Nullable String, @NonNull String>` is `Holder<String?, String>`,
//! where the unqualified `Holder<String, String>` is `Holder<String!, String!>`. `Holder` is a Java
//! class, so its arguments are invariant and an unqualified use cannot stand in for a qualified
//! one. The qualifier is read from a classfile's `Runtime*TypeAnnotations` type path and from a
//! Java source's annotation uses alike, on a return type, a parameter, a field, a nested argument
//! and a wildcard bound.

use super::common;

fn annotation(name: &str) -> String {
    format!(
        "package org.checkerframework.checker.nullness.qual;\n\
         import java.lang.annotation.*;\n\
         @Target({{ElementType.TYPE_USE, ElementType.TYPE_PARAMETER}})\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface {name} {{}}\n"
    )
}

const API: &str = "import org.checkerframework.checker.nullness.qual.NonNull;\n\
    import org.checkerframework.checker.nullness.qual.Nullable;\n\
    import java.util.List;\n\
    public class Api<T> {\n\
    \x20   public static class Holder<A, B> {}\n\
    \x20   public Holder<@Nullable String, @NonNull String> result() { return null; }\n\
    \x20   public Holder<@Nullable T, @Nullable Throwable> generic() { return null; }\n\
    \x20   public Holder<String, String> plain() { return null; }\n\
    \x20   public void take(Holder<@Nullable String, @NonNull String> holder) {}\n\
    \x20   public Holder<@Nullable String, String> field;\n\
    \x20   public List<Holder<@Nullable String, String>> nested() { return null; }\n\
    \x20   public List<? extends @Nullable String> wildcard() { return null; }\n\
    \x20   public Holder<@NonNull List<String>, String> collections() { return null; }\n\
    \x20   public java.util.List<@Nullable String> qualified() { return null; }\n\
    \x20   public Api.Holder<@Nullable String, String> staticNested() { return null; }\n\
    }\n";

const USE: &str = "fun result(api: Api<Int>): Api.Holder<String?, String> = api.result()\n\
    fun generic(api: Api<Int>): Api.Holder<Int?, Throwable?> = api.generic()\n\
    fun plain(api: Api<Int>): Api.Holder<String, String> = api.plain()\n\
    fun take(api: Api<Int>, holder: Api.Holder<String?, String>) = api.take(holder)\n\
    fun field(api: Api<Int>): Api.Holder<String?, String> = api.field\n\
    fun nested(api: Api<Int>): List<Api.Holder<String?, String>> = api.nested()\n\
    fun wildcard(api: Api<Int>): List<String?> = api.wildcard()\n\
    fun strictResult(api: Api<Int>): Api.Holder<String, String> = api.result()\n\
    fun strictTake(api: Api<Int>, holder: Api.Holder<String, String>) = api.take(holder)\n\
    fun strictField(api: Api<Int>): Api.Holder<String, String> = api.field\n\
    fun strictNested(api: Api<Int>): List<Api.Holder<String, String>> = api.nested()\n\
    fun strictWildcard(api: Api<Int>): List<String> = api.wildcard()\n\
    fun collections(api: Api<Int>): Api.Holder<List<String>, String> = api.collections()\n\
    fun qualified(api: Api<Int>): List<String?> = api.qualified()\n\
    fun strictQualified(api: Api<Int>): List<String> = api.qualified()\n\
    fun staticNested(api: Api<Int>): Api.Holder<String?, String> = api.staticNested()\n\
    fun strictStaticNested(api: Api<Int>): Api.Holder<String, String> = api.staticNested()\n";

fn assert_matches_kotlinc(result: &common::CompilerDiagnosticResult, tag: &str) {
    assert_eq!(result.krusty_code, result.reference_code, "{tag}");
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        common::rendered_error_blocks(&result.reference_stderr, true),
        "{tag}"
    );
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        EXPECTED_ERRORS,
        "{tag}"
    );
}

const EXPECTED_ERRORS: [&str; 7] = [
    "Use.kt:8:63: return type mismatch: expected 'Api.Holder<String, String>', actual 'Api.Holder<String?, String>!'.",
    "Use.kt:9:78: argument type mismatch: actual type is 'Api.Holder<String, String>', but 'Api.Holder<String?, String>!' was expected.",
    "Use.kt:10:62: return type mismatch: expected 'Api.Holder<String, String>', actual 'Api.Holder<String?, String!>!'.",
    "Use.kt:11:69: return type mismatch: expected 'List<Api.Holder<String, String>>', actual '(Mutable)List<Api.Holder<String?, String!>!>!'.",
    "Use.kt:12:51: return type mismatch: expected 'List<String>', actual '(Mutable)List<out String?>!'.",
    "Use.kt:15:52: return type mismatch: expected 'List<String>', actual '(Mutable)List<String?>!'.",
    "Use.kt:17:69: return type mismatch: expected 'Api.Holder<String, String>', actual 'Api.Holder<String?, String!>!'.",
];

#[test]
fn classfile_type_argument_qualifiers_fix_the_arguments_like_kotlinc() {
    let mut java = vec![
        ("NonNull.java".to_string(), annotation("NonNull")),
        ("Nullable.java".to_string(), annotation("Nullable")),
    ];
    java.push(("Api.java".to_string(), API.to_string()));
    let (library, _) = common::javac_compile(&java, &[]).expect("javac compiles the Java API");
    let result = common::compiler_diagnostics(&[("Use.kt", USE)], &[library]);
    assert_matches_kotlinc(&result, "classfile");
}

#[test]
fn java_source_type_argument_qualifiers_fix_the_arguments_like_kotlinc() {
    let (annotations, _) = common::javac_compile(
        &[
            ("NonNull.java".to_string(), annotation("NonNull")),
            ("Nullable.java".to_string(), annotation("Nullable")),
        ],
        &[],
    )
    .expect("javac compiles the annotations");
    let result =
        common::compiler_diagnostics(&[("Api.java", API), ("Use.kt", USE)], &[annotations]);
    assert_matches_kotlinc(&result, "java source");
}
