//! Java declarations annotated with JSR-305 and the other nullability annotations kotlinc enhances
//! at `strict` without any `-Xjsr305` argument: `@CheckForNull` and `@Nullable` members are `T?`,
//! `@Nonnull` ones are `T`, and `@Nonnull(when = ...)` states what its constant says. The facts are
//! read from a classfile and from a Java source alike.

use std::path::PathBuf;

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

/// `package.Name`, declared as the annotation libraries declare it.
fn annotation(package: &str, name: &str, members: &str) -> (String, String) {
    (
        format!("{}/{name}.java", package.replace('.', "/")),
        format!(
            "package {package};\n\
             import java.lang.annotation.*;\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface {name} {{ {members} }}\n"
        ),
    )
}

/// The annotation libraries, one classpath directory per package: several declare the same simple
/// name, and one javac run takes each file name once.
fn annotation_libraries() -> Vec<PathBuf> {
    let when = (
        "javax/annotation/meta/When.java".to_string(),
        "package javax.annotation.meta;\npublic enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }\n"
            .to_string(),
    );
    let packages = [
        vec![
            when,
            annotation(
                "javax.annotation",
                "Nonnull",
                "javax.annotation.meta.When when() default javax.annotation.meta.When.ALWAYS;",
            ),
            annotation("javax.annotation", "Nullable", ""),
            annotation("javax.annotation", "CheckForNull", ""),
        ],
        vec![annotation("jakarta.annotation", "Nullable", "")],
        vec![annotation("androidx.annotation", "Nullable", "")],
        vec![annotation(
            "edu.umd.cs.findbugs.annotations",
            "CheckForNull",
            "",
        )],
        vec![annotation("lombok", "NonNull", "")],
    ];
    packages
        .iter()
        .map(|sources| {
            common::javac_compile(sources, &[])
                .expect("javac compiles the annotations")
                .0
        })
        .collect()
}

const API: &str = "import javax.annotation.CheckForNull;\n\
    import javax.annotation.Nonnull;\n\
    import javax.annotation.meta.When;\n\
    public class Api {\n\
    \x20   @CheckForNull public String find() { return null; }\n\
    \x20   @javax.annotation.Nullable public String label;\n\
    \x20   @Nonnull(when = When.MAYBE) public String maybe() { return null; }\n\
    \x20   @Nonnull(when = javax.annotation.meta.When.NEVER) public String never() { return null; }\n\
    \x20   @Nonnull(when = When.UNKNOWN) public String unknown() { return \"\"; }\n\
    \x20   @jakarta.annotation.Nullable public String jakarta() { return null; }\n\
    \x20   @androidx.annotation.Nullable public String androidx() { return null; }\n\
    \x20   @edu.umd.cs.findbugs.annotations.CheckForNull public String findbugs() { return null; }\n\
    \x20   public void save(@Nonnull String value) {}\n\
    \x20   public void keep(@Nonnull(when = When.ALWAYS) String value) {}\n\
    \x20   public void store(@lombok.NonNull String value) {}\n\
    \x20   public void pass(@Nonnull(when = When.MAYBE) String value) {}\n\
    }\n";

const USE: &str = "fun find(api: Api): Int = api.find().length\n\
    fun label(api: Api): Int = api.label.length\n\
    fun maybe(api: Api): Int = api.maybe().length\n\
    fun never(api: Api): Int = api.never().length\n\
    fun unknown(api: Api): Int = api.unknown().length\n\
    fun jakarta(api: Api): Int = api.jakarta().length\n\
    fun androidx(api: Api): Int = api.androidx().length\n\
    fun findbugs(api: Api): Int = api.findbugs().length\n\
    fun save(api: Api) = api.save(null)\n\
    fun keep(api: Api) = api.keep(null)\n\
    fun store(api: Api) = api.store(null)\n\
    fun pass(api: Api) = api.pass(null)\n";

fn unsafe_at(location: &str) -> String {
    format!("Use.kt:{location}: {}", expected_unsafe_call("String?"))
}

fn null_at(location: &str) -> String {
    format!("Use.kt:{location}: null cannot be a value of a non-null type 'String'.")
}

fn assert_rejected_like_kotlinc(result: &common::CompilerDiagnosticResult, expected: &[String]) {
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

/// `maybe` and `never` are nullable through their `when`, `unknown` stays flexible and accepts the
/// dereference, and `pass`, a `MAYBE` parameter, accepts `null`.
fn expected_errors() -> [String; 10] {
    [
        unsafe_at("1:37"),
        unsafe_at("2:37"),
        unsafe_at("3:39"),
        unsafe_at("4:39"),
        unsafe_at("6:43"),
        unsafe_at("7:45"),
        unsafe_at("8:45"),
        null_at("9:31"),
        null_at("10:31"),
        null_at("11:33"),
    ]
}

#[test]
fn classfile_jsr305_annotations_are_enforced_without_a_flag() {
    let mut classpath = annotation_libraries();
    let api = [("Api.java".to_string(), API.to_string())];
    let (library, _) =
        common::javac_compile(&api, &classpath).expect("javac compiles the Java API");
    classpath.push(library);
    let result = common::compiler_diagnostics(&[("Use.kt", USE)], &classpath);
    assert_rejected_like_kotlinc(&result, &expected_errors());
}
#[test]
fn java_source_jsr305_annotations_are_enforced_without_a_flag() {
    let result = common::compiler_diagnostics(
        &[("Api.java", API), ("Use.kt", USE)],
        &annotation_libraries(),
    );
    assert_rejected_like_kotlinc(&result, &expected_errors());
}

/// Only JSR-305's `when` names a constant; another annotation may declare an element of that name
/// with any type.
#[test]
fn an_unrelated_when_element_does_not_stop_a_java_source_from_parsing() {
    let annotations = [
        annotation("sample", "Scheduled", "String when();"),
        annotation("sample", "Retry", "int when();"),
        annotation("sample", "Rule", "String[] when();"),
    ];
    let (library, _) =
        common::javac_compile(&annotations, &[]).expect("javac compiles the annotations");
    const JAVA: &str = "import sample.*;\n\
        public class Jobs {\n\
        \x20   @Scheduled(when = \"daily\") public String daily() { return \"\"; }\n\
        \x20   @Retry(when = 3) public String retry() { return \"\"; }\n\
        \x20   @Rule(when = {\"a\", \"b\"}) public String rule() { return \"\"; }\n\
        }\n";
    const KOTLIN: &str = "fun lengths(jobs: Jobs): Int =\n\
        \x20   jobs.daily().length + jobs.retry().length + jobs.rule().length\n\
        fun wrong(jobs: Jobs): Int = jobs.daily()\n";
    let result =
        common::compiler_diagnostics(&[("Jobs.java", JAVA), ("Use.kt", KOTLIN)], &[library]);
    assert_rejected_like_kotlinc(
        &result,
        &["Use.kt:3:30: return type mismatch: expected 'Int', actual 'String!'.".to_string()],
    );
}
