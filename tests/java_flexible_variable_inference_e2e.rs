//! A Java type-variable occurrence is flexible (`T!`). A nullable argument fixes a root flexible
//! parameter to its nullable type, while a flexible variable nested below an array keeps the
//! enclosing structural inference used by kotlinc.

use super::common;
use super::diagnostics_parity_support::errors;
use std::path::Path;

fn java_arrays_classpath() -> std::path::PathBuf {
    common::javac_compile(
        &[(
            "JavaArrays.java".to_string(),
            "public final class JavaArrays {\n\
             \x20 public static <T> T[] copy(T[] values) { return values.clone(); }\n\
             }\n"
            .to_string(),
        )],
        &[],
    )
    .expect("javac compiles the generic Java array producer")
    .0
}

fn expect_box_with_java_arrays(source: &str, stem: &str, dependency: &Path) {
    let classpath = [dependency.to_path_buf()];
    let reference = common::kotlinc_box_result_with_classpath(source, &classpath);
    assert_eq!(reference, "OK", "{stem}: kotlinc fixture must succeed");
    assert_eq!(
        common::expect_box_run(
            source,
            stem,
            &[dependency.to_path_buf(), common::stdlib_jar()],
            Some(common::jdk_modules().as_path()),
        ),
        reference,
        "{stem}: krusty and kotlinc box results differ",
    );
}

#[test]
fn nullable_argument_to_a_flexible_variable_is_rejected_like_kotlinc() {
    let source = "import java.util.Collections\n\
                  \n\
                  fun <E> single(x: E?): List<E> = Collections.singletonList(x)\n\
                  fun named(x: String?): List<String> = Collections.singletonList(x)\n";
    let result =
        common::compiler_diagnostics(&[("FlexibleVariable.kt", source)], &[common::stdlib_jar()]);
    assert_ne!(result.reference_code, 0, "kotlinc must reject the fixture");
    assert_ne!(result.krusty_code, 0, "krusty must reject the fixture");
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty, reference);
    assert_eq!(
        krusty
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (
                3,
                34,
                "return type mismatch: expected 'List<E (of fun <E> single)>', actual '(Mutable)List<E? (of fun <E> single)>!'."
            ),
            (
                4,
                39,
                "return type mismatch: expected 'List<String>', actual '(Mutable)List<String?>!'."
            ),
        ]
    );
}

#[test]
fn flexible_array_element_reaches_an_expected_non_null_list_like_kotlinc() {
    let dependency = java_arrays_classpath();
    expect_box_with_java_arrays(
        "import java.util.Arrays\n\
         \n\
         fun copy(): List<String> =\n\
         \x20   Arrays.asList(*JavaArrays.copy(arrayOf(\"O\", \"K\")))\n\
         \n\
         fun box(): String = copy()[0] + copy()[1]\n",
        "FlexibleArrayElement",
        &dependency,
    );
}

#[test]
fn named_argument_preserves_a_nested_flexible_array_element_like_kotlinc() {
    let dependency = java_arrays_classpath();
    expect_box_with_java_arrays(
        "import java.util.Arrays\n\
         \n\
         fun <T> forward(value: List<T>): List<T> = value\n\
         fun copy(): List<String> =\n\
         \x20   forward(value = Arrays.asList(*JavaArrays.copy(arrayOf(\"O\", \"K\"))))\n\
         \n\
         fun box(): String = copy()[0] + copy()[1]\n",
        "NamedFlexibleArrayElement",
        &dependency,
    );
}

#[test]
fn null_argument_of_a_java_type_variable_uses_the_expected_type() {
    let source = "import java.util.concurrent.CompletableFuture\n\
                  import java.util.concurrent.Future\n\
                  \n\
                  fun nullable(): Future<String?> = CompletableFuture.completedFuture(null)\n\
                  fun present(): Future<String> = CompletableFuture.completedFuture(null)\n\
                  fun same(): CompletableFuture<String?> = CompletableFuture.completedFuture(null)\n";
    let result = common::compiler_diagnostics(
        &[("NullJavaTypeArgument.kt", source)],
        &[common::stdlib_jar()],
    );
    assert_eq!(
        result.reference_code, 0,
        "kotlinc accepts the fixture: {}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 0,
        "krusty accepts the fixture: {}{}",
        result.krusty_stderr, result.krusty_stdout
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 0, "no diagnostics, got {krusty:?}");
    assert_eq!(
        reference.len(),
        0,
        "kotlinc emits no diagnostics: {reference:?}"
    );
    assert_eq!(krusty, reference);
}

#[test]
fn a_typed_argument_of_a_java_type_variable_still_reports_the_expected_mismatch() {
    let source = "import java.util.Collections\n\
                  import java.util.concurrent.CompletableFuture\n\
                  import java.util.concurrent.Future\n\
                  \n\
                  fun bad(): Future<Int> = CompletableFuture.completedFuture(\"no\")\n\
                  fun typed(x: String?): List<String> = Collections.singletonList(x)\n";
    let result = common::compiler_diagnostics(
        &[("NullJavaTypeArgumentMismatch.kt", source)],
        &[common::stdlib_jar()],
    );
    assert_ne!(result.reference_code, 0, "kotlinc must reject the fixture");
    assert_ne!(result.krusty_code, 0, "krusty must reject the fixture");
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 2, "two diagnostics, got {krusty:?}");
    assert_eq!(
        reference.len(),
        2,
        "kotlinc emits two diagnostics: {reference:?}"
    );
    assert_eq!(krusty, reference);
    assert_eq!(
        krusty
            .iter()
            .map(|error| (
                error.file.as_str(),
                error.line,
                error.column,
                error.message.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            (
                "NullJavaTypeArgumentMismatch.kt",
                5,
                26,
                "return type mismatch: expected 'Future<Int>', actual 'CompletableFuture<String!>!'."
            ),
            (
                "NullJavaTypeArgumentMismatch.kt",
                6,
                39,
                "return type mismatch: expected 'List<String>', actual '(Mutable)List<String?>!'."
            ),
        ]
    );
}

#[test]
fn explicit_primitive_type_argument_of_a_java_method_stays_flexible() {
    let dependency = common::javac_compile(
        &[(
            "Box.java".to_string(),
            "public class Box<T> {\n\
             \x20 public static <T> Box<T> create() { return new Box<T>(); }\n\
             }\n"
            .to_string(),
        )],
        &[],
    )
    .expect("javac compiles the generic Java box")
    .0;
    let source = "fun bad(): Box<String?> = Box.create<Int>()\n";
    let result = common::compiler_diagnostics(
        &[("ExplicitPrimitive.java.kt", source)],
        &[dependency, common::stdlib_jar()],
    );
    assert_ne!(result.reference_code, 0, "kotlinc must reject the fixture");
    assert_ne!(result.krusty_code, 0, "krusty must reject the fixture");
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 1, "one diagnostic, got {krusty:?}");
    assert_eq!(
        reference.len(),
        1,
        "kotlinc emits one diagnostic: {reference:?}"
    );
    assert_eq!(krusty, reference);
    assert_eq!(
        krusty
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [(
            1,
            27,
            "return type mismatch: expected 'Box<String?>', actual 'Box<Int!>!'."
        )]
    );
}

fn java_box_classpath() -> std::path::PathBuf {
    common::javac_compile(
        &[(
            "JavaBox.java".to_string(),
            "public class JavaBox<T> {\n\
             \x20 public JavaBox(T b) { a = b; }\n\
             \x20 public T a;\n\
             }\n"
            .to_string(),
        )],
        &[],
    )
    .expect("javac compiles JavaBox")
    .0
}

const NULL_JAVA_BOX_SUPPLIER: &str = "\
import java.util.function.Supplier

fun test() {
    Supplier<String> {
        JavaBox(null).a
    }
    val sam: Supplier<String> = Supplier {
        JavaBox(null).a
    }
    val sam2 = object : Supplier<String> {
        override fun get() = JavaBox(null).a
    }
}
";

#[test]
fn null_java_box_supplier_is_rejected_without_precise_simplification() {
    let result = common::compiler_diagnostics(
        &[("Off.kt", NULL_JAVA_BOX_SUPPLIER)],
        &[java_box_classpath(), common::stdlib_jar()],
    );
    common::expect_identical_rejection(&result, "default flexible-lower inference");
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        common::rendered_error_blocks(&result.reference_stderr, true)
    );
}

#[test]
fn the_precise_simplification_switch_follows_the_reference_feature_catalog() {
    const FEATURE: &str = "PreciseSimplificationToFlexibleLowerConstraint";
    let argument = format!("-XXLanguage:+{FEATURE}");
    let result = common::compiler_diagnostics_with_shared_args(
        &[("On.kt", NULL_JAVA_BOX_SUPPLIER)],
        &[java_box_classpath(), common::stdlib_jar()],
        std::slice::from_ref(&argument),
    );
    let release = krusty::kotlin_version::environment_release();
    let features = krusty::features::LangFeatures::for_release_default(release);
    if features.table().get(FEATURE).is_some() {
        assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
        assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
        assert_eq!(result.krusty_stderr, result.reference_stderr);
        assert!(errors(&result.krusty_stdout).is_empty());
    } else {
        let warning = format!(
            "unknown language feature '{FEATURE}' in passed internal argument '{argument}'"
        );
        assert_eq!(
            common::compiler_module_warnings(&result.reference_stderr),
            vec![warning.clone()]
        );
        assert_eq!(
            common::compiler_module_warnings(&result.krusty_stderr),
            vec![warning]
        );
        assert_eq!(
            common::compiler_warnings(&result.krusty_stderr),
            common::compiler_warnings(&result.reference_stderr)
        );
        common::expect_identical_rejection(&result, "removed flexible-lower switch");
        assert_eq!(
            common::rendered_error_blocks(&result.krusty_stderr, true),
            common::rendered_error_blocks(&result.reference_stderr, true)
        );
    }
}

#[test]
fn a_java_sam_constructor_checks_explicit_and_contextual_results_at_the_value() {
    let source = r#"import java.util.function.Supplier
fun check(maybe: String?, unknown: Int?) {
    Supplier<String> { null }
    Supplier<String> { maybe }
    Supplier<String> { unknown }
    val a: Supplier<String> = Supplier { null }
    val b: Supplier<String> = Supplier { maybe }
    val c: Supplier<String> = Supplier { unknown }
    Supplier<String> { return@Supplier null }
    val d: Supplier<String> = Supplier { return@Supplier maybe }
}
"#;
    let result = common::compiler_diagnostics(&[("Tails.kt", source)], &[common::stdlib_jar()]);
    common::expect_identical_rejection(&result, "explicit and contextual Java SAM results");
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        common::rendered_error_blocks(&result.reference_stderr, true)
    );
}

#[test]
fn nullable_argument_result_publishes_a_rigid_nullable_element_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc_jdk(
        "NullableElement",
        "fun <E> s(x: E?) = java.util.Collections.singletonList(x)\n\
         fun n(x: String?) = java.util.Collections.singletonList(x)\n\
         fun z() = java.util.Collections.singletonList(null)\n",
        &["NullableElementKt"],
    );
}
