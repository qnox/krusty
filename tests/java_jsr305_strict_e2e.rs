//! `-Xjsr305=strict` against a compiled Java library: the nicknames and container defaults JSR-305
//! lets a library declare change its Java types, each at the level the flag and `@UnderMigration`
//! give it.

use std::path::PathBuf;

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

fn annotation(name: &str, meta: &str, members: &str) -> (String, String) {
    let (package, simple) = name.rsplit_once('.').expect("a qualified name");
    (
        format!("{}/{simple}.java", package.replace('.', "/")),
        format!(
            "package {package};\n\
             import java.lang.annotation.*;\n\
             {meta}\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface {simple} {{ {members} }}\n"
        ),
    )
}

/// The JSR-305 annotations and the annotations `kotlin-annotations-jvm` adds to them.
pub(super) fn jsr305() -> PathBuf {
    let sources = [
        (
            "javax/annotation/meta/When.java".to_string(),
            "package javax.annotation.meta;\n\
             public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }\n"
                .to_string(),
        ),
        annotation("javax.annotation.meta.TypeQualifierNickname", "", ""),
        annotation(
            "javax.annotation.meta.TypeQualifierDefault",
            "",
            "ElementType[] value() default {};",
        ),
        annotation(
            "javax.annotation.Nonnull",
            "",
            "javax.annotation.meta.When when() default javax.annotation.meta.When.ALWAYS;",
        ),
        annotation("javax.annotation.CheckForNull", "", ""),
        annotation("javax.annotation.ParametersAreNonnullByDefault", "", ""),
        (
            "kotlin/annotations/jvm/MigrationStatus.java".to_string(),
            "package kotlin.annotations.jvm;\n\
             public enum MigrationStatus { STRICT, WARN, IGNORE }\n"
                .to_string(),
        ),
        annotation(
            "kotlin.annotations.jvm.UnderMigration",
            "",
            "MigrationStatus status();",
        ),
    ];
    common::javac_compile(&sources, &[])
        .expect("javac compiles the JSR-305 annotations")
        .0
}

pub(super) fn compile_java(sources: &[(&str, &str)]) -> Vec<PathBuf> {
    let mut classpath = vec![jsr305()];
    let sources: Vec<_> = sources
        .iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect();
    let (library, _) =
        common::javac_compile(&sources, &classpath).expect("javac compiles the Java library");
    classpath.push(library);
    classpath
}

/// Both compilers reject `kotlin` with the same errors under `flags`.
fn assert_rejected_like_kotlinc(
    kotlin: &str,
    classpath: &[PathBuf],
    flags: &[&str],
    expected: &[&str],
) {
    let flags: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
    let result =
        common::compiler_diagnostics_with_shared_args(&[("Use.kt", kotlin)], classpath, &flags);
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        expected
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
}

/// The program of the report: a package default for parameters beside an explicit `@CheckForNull`.
#[test]
fn a_package_default_makes_parameters_non_null() {
    let classpath = compile_java(&[
        (
            "lib/package-info.java",
            "@javax.annotation.ParametersAreNonnullByDefault\npackage lib;\n",
        ),
        (
            "lib/Api.java",
            "package lib;\n\
             public class Api {\n\
             \x20   @javax.annotation.CheckForNull public String find() { return null; }\n\
             \x20   public void save(String s) {}\n\
             \x20   public static final class Nested { public void save(String s) {} }\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Api\n\
        \n\
        fun length(api: Api): Int = api.find().length\n\
        \n\
        fun save(api: Api) = api.save(null)\n\
        fun nested(api: Api.Nested) = api.save(null)\n";
    assert_rejected_like_kotlinc(
        kotlin,
        &classpath,
        &["-Xjsr305=strict"],
        &[
            &unsafe_call("3:39"),
            "Use.kt:5:31: null cannot be a value of a non-null type 'String'.",
            "Use.kt:6:40: null cannot be a value of a non-null type 'String'.",
        ],
    );
}

const DECLARED: &[(&str, &str)] = &[
    (
        "lib/Maybe.java",
        "package lib;\n\
         import javax.annotation.Nonnull;\n\
         import javax.annotation.meta.*;\n\
         import java.lang.annotation.*;\n\
         @TypeQualifierNickname @Nonnull(when = When.MAYBE)\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface Maybe {}\n",
    ),
    (
        "lib/NonNullApi.java",
        "package lib;\n\
         import javax.annotation.Nonnull;\n\
         import javax.annotation.meta.TypeQualifierDefault;\n\
         import java.lang.annotation.*;\n\
         @Nonnull @TypeQualifierDefault({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD})\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface NonNullApi {}\n",
    ),
    (
        "lib/NullableFields.java",
        "package lib;\n\
         import javax.annotation.CheckForNull;\n\
         import javax.annotation.meta.TypeQualifierDefault;\n\
         import java.lang.annotation.*;\n\
         import static java.lang.annotation.ElementType.FIELD;\n\
         @CheckForNull @TypeQualifierDefault(FIELD)\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface NullableFields {}\n",
    ),
    (
        "lib/Migrating.java",
        "package lib;\n\
         import javax.annotation.Nonnull;\n\
         import javax.annotation.meta.*;\n\
         import java.lang.annotation.*;\n\
         import kotlin.annotations.jvm.*;\n\
         @TypeQualifierNickname @Nonnull(when = When.MAYBE)\n\
         @UnderMigration(status = MigrationStatus.STRICT)\n\
         @Retention(RetentionPolicy.RUNTIME)\n\
         public @interface Migrating {}\n",
    ),
    (
        "lib/Api.java",
        "package lib;\n\
         @NonNullApi\n\
         public class Api {\n\
         \x20   public String name = \"\";\n\
         \x20   @javax.annotation.CheckForNull public static String title;\n\
         \x20   public static String footer = \"\";\n\
         \x20   public Api() {}\n\
         \x20   public Api(String name) {}\n\
         \x20   @Maybe public String maybe() { return null; }\n\
         \x20   public String plain() { return \"\"; }\n\
         \x20   public void save(String s) {}\n\
         \x20   public void keep(@Maybe String s) {}\n\
         \x20   @NullableFields\n\
         \x20   public static class Inner { public String label; }\n\
         }\n",
    ),
    (
        "lib/Migrated.java",
        "package lib;\n\
         public class Migrated {\n\
         \x20   @Migrating public String find() { return null; }\n\
         }\n",
    ),
];

const DECLARED_USE: &str = "import lib.*\n\
    fun maybe(api: Api): Int = api.maybe().length\n\
    fun plain(api: Api): String = api.plain()\n\
    fun name(api: Api): String = api.name\n\
    fun save(api: Api) = api.save(null)\n\
    fun keep(api: Api) = api.keep(null)\n\
    fun label(inner: Api.Inner): Int = inner.label.length\n\
    fun migrated(migrated: Migrated): Int = migrated.find().length\n\
    fun title(): Int = Api.title.length\n\
    fun footer(): String = Api.footer\n\
    fun create() = Api(null)\n";

fn unsafe_call(location: &str) -> String {
    format!("Use.kt:{location}: {}", expected_unsafe_call("String?"))
}

#[test]
fn declared_nicknames_and_defaults_apply_at_strict() {
    let classpath = compile_java(DECLARED);
    let expected = [
        unsafe_call("2:39"),
        "Use.kt:5:31: null cannot be a value of a non-null type 'String'.".to_string(),
        unsafe_call("7:47"),
        unsafe_call("8:56"),
        unsafe_call("9:29"),
        "Use.kt:11:20: null cannot be a value of a non-null type 'String'.".to_string(),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_rejected_like_kotlinc(DECLARED_USE, &classpath, &["-Xjsr305=strict"], &expected);
}

/// Without the flag only `@UnderMigration(status = STRICT)` changes a type, and one annotation can
/// be made strict on its own.
#[test]
fn each_annotation_takes_its_own_level() {
    let classpath = compile_java(DECLARED);
    // `title` states `@CheckForNull` itself, which needs no flag.
    let migrated = unsafe_call("8:56");
    let title = unsafe_call("9:29");
    assert_rejected_like_kotlinc(DECLARED_USE, &classpath, &[], &[&migrated, &title]);
    let maybe = unsafe_call("2:39");
    assert_rejected_like_kotlinc(
        DECLARED_USE,
        &classpath,
        &["-Xjsr305=@lib.Maybe:strict"],
        &[&maybe, &migrated, &title],
    );
}

/// The same declarations as Java sources of the compilation: the package default, a default and
/// nicknames the sources declare themselves, and a class that carries them.
#[test]
fn java_sources_declare_nicknames_and_defaults_too() {
    let mut sources = DECLARED.to_vec();
    sources.push((
        "other/package-info.java",
        "@javax.annotation.ParametersAreNonnullByDefault\npackage other;\n",
    ));
    sources.push((
        "other/Store.java",
        "package other;\n\
         public class Store {\n\
         \x20   public void save(String s) {}\n\
         \x20   public static final class Nested { public void save(String s) {} }\n\
         }\n",
    ));
    let store = "Use.kt:12:44: null cannot be a value of a non-null type 'String'.";
    let nested = "Use.kt:13:54: null cannot be a value of a non-null type 'String'.";
    let kotlin = format!(
        "{}fun store(store: other.Store) = store.save(null)\n\
         fun nested(nested: other.Store.Nested) = nested.save(null)\n",
        DECLARED_USE
    );
    sources.push(("Use.kt", &kotlin));
    let result = common::compiler_diagnostics_with_shared_args(
        &sources,
        &[jsr305()],
        &["-Xjsr305=strict".to_string()],
    );
    let expected = [
        unsafe_call("2:39"),
        "Use.kt:5:31: null cannot be a value of a non-null type 'String'.".to_string(),
        unsafe_call("7:47"),
        unsafe_call("8:56"),
        unsafe_call("9:29"),
        "Use.kt:11:20: null cannot be a value of a non-null type 'String'.".to_string(),
        store.to_string(),
        nested.to_string(),
    ];
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        expected
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
}

/// A default qualifier written on a field itself applies to it, as one on a method does.
#[test]
fn a_default_written_on_a_field_applies_to_it() {
    let classpath = compile_java(&[
        (
            "lib/MaybeFields.java",
            "package lib;\n\
             import java.lang.annotation.*;\n\
             @javax.annotation.Nonnull(when = javax.annotation.meta.When.MAYBE)\n\
             @javax.annotation.meta.TypeQualifierDefault(ElementType.FIELD)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface MaybeFields {}\n",
        ),
        (
            "lib/Fields.java",
            "package lib;\n\
             public class Fields {\n\
             \x20   @MaybeFields public String text;\n\
             \x20   @MaybeFields public static String shared;\n\
             }\n",
        ),
    ]);
    let kotlin = "import lib.Fields\n\
        \n\
        fun text(fields: Fields): Int = fields.text.length\n\
        fun shared(): Int = Fields.shared.length\n";
    assert_rejected_like_kotlinc(
        kotlin,
        &classpath,
        &["-Xjsr305=strict"],
        &[&unsafe_call("3:44"), &unsafe_call("4:34")],
    );
}
