//! A Java SAM constructor accepts an explicit lambda parameter that drops `?` from the expected
//! parameter, or names a non-null supertype of it. A Kotlin fun interface keeps the `?`, and an
//! unrelated parameter builds the SAM from that parameter instead of the expected instantiation.

use super::common;
use super::diagnostics_parity_support::errors;
use super::diagnostics_parity_support::expected_unsafe_call;

#[test]
fn java_sam_accepts_a_non_null_explicit_parameter() {
    let source = "import java.util.function.Consumer\n\
                  \n\
                  fun interface KCons<T> {\n\
                      fun accept(value: T)\n\
                  }\n\
                  \n\
                  fun accepted(): Consumer<String?> = Consumer { value: String -> }\n\
                  fun wider(): Consumer<String?> = Consumer { value: CharSequence -> }\n\
                  fun kotlinFace(): KCons<String?> = KCons { value: String -> }\n\
                  fun unrelated(): Consumer<Int?> = Consumer { value: String -> }\n";
    let result = common::compiler_diagnostics(&[("SamNullableParameter.kt", source)], &[]);
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the unrelated and Kotlin-interface cases"
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the unrelated and Kotlin-interface cases"
    );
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
                "SamNullableParameter.kt",
                9,
                36,
                "return type mismatch: expected 'KCons<String?>', actual 'KCons<String>'."
            ),
            (
                "SamNullableParameter.kt",
                10,
                35,
                "return type mismatch: expected 'Consumer<Int?>', actual 'Consumer<String>'."
            ),
        ]
    );
}

/// A written type argument is the constructed type. `Consumer<Int> { value: String -> }` stays
/// `Consumer<Int>` and keeps the parameter mismatch; it is not reopened as `Consumer<String>`.
#[test]
fn explicit_sam_type_argument_is_not_reopened() {
    let source = "import java.util.function.Consumer\n\
                  \n\
                  fun rejected() {\n\
                  \x20   val c = Consumer<Int> { value: String -> }\n\
                  \x20   c.accept(1)\n\
                  \x20   c.accept(\"x\")\n\
                  }\n\
                  \n\
                  fun explicitFits(): Consumer<String?> = Consumer<String?> { value: String -> }\n";
    let result = common::compiler_diagnostics(&[("ExplicitSam.kt", source)], &[]);
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the Int parameter"
    );
    assert_ne!(result.krusty_code, 0, "krusty rejects the Int parameter");
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(
        krusty, reference,
        "krusty {krusty:?}\nkotlinc {reference:?}"
    );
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
                "ExplicitSam.kt",
                4,
                29,
                "parameter type mismatch: actual type is 'String', but 'Int!' was expected."
            ),
            (
                "ExplicitSam.kt",
                6,
                14,
                "argument type mismatch: actual type is 'String', but 'Int' was expected."
            ),
        ]
    );
}

/// `@Nullable String` is a definite nullable parameter. The lambda has to accept null, so a
/// non-null parameter is rejected. An unannotated Java parameter stays platform and still accepts
/// the non-null spelling; that case is the constructor above.
#[test]
fn nullable_java_sam_parameter_rejects_a_non_null_lambda() {
    const NULLABLE: &str = "package org.jetbrains.annotations;\n\
        import java.lang.annotation.*;\n\
        @Retention(RetentionPolicy.CLASS)\n\
        @Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, \
        ElementType.LOCAL_VARIABLE, ElementType.TYPE_USE})\n\
        public @interface Nullable { String value() default \"\"; }\n";
    const FACE: &str = "import org.jetbrains.annotations.Nullable;\n\
        public interface NullableConsumer {\n\
        \x20   void accept(@Nullable String value);\n\
        }\n";
    let Some((java_dir, _)) = common::javac_compile(
        &[
            (
                "org/jetbrains/annotations/Nullable.java".to_string(),
                NULLABLE.to_string(),
            ),
            ("NullableConsumer.java".to_string(), FACE.to_string()),
        ],
        &[],
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = "fun rejected(): NullableConsumer = NullableConsumer { value: String -> }\n\
                  fun accepted(): NullableConsumer = NullableConsumer { value: String? -> }\n";
    let result = common::compiler_diagnostics(
        &[("NullableSam.kt", source)],
        std::slice::from_ref(&java_dir),
    );
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the non-null parameter"
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the non-null parameter"
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(
        krusty, reference,
        "krusty {krusty:?}\nkotlinc {reference:?}"
    );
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
        [(
            "NullableSam.kt",
            1,
            53,
            "argument type mismatch: actual type is '(String) -> Unit', but '(String?) -> Unit' was expected."
        )]
    );
}

/// An explicit `String?` on a Java constructor's functional parameter stays `String?`. The
/// inferred lambda parameter rejects a bare call with kotlinc's diagnostic for the selected release.
#[test]
fn explicit_nullable_java_type_argument_rejects_an_unsafe_call() {
    const FACE: &str = "public class J<T> {\n\
        \x20   J(F<T> f) {}\n\
        \n\
        \x20   public interface F<E> {\n\
        \x20       void foo(E e);\n\
        \x20   }\n\
        }\n";
    let Some((java_dir, _)) =
        common::javac_compile(&[("J.java".to_string(), FACE.to_string())], &[])
    else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = "fun main() {\n    J<String?> { x ->\n        x.length\n    }\n}\n";
    let result =
        common::compiler_diagnostics(&[("main.kt", source)], std::slice::from_ref(&java_dir));
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the nullable receiver: {}",
        result.reference_stderr
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the nullable receiver: {}",
        result.krusty_stderr
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 1, "one diagnostic, got {krusty:?}");
    assert_eq!(
        reference.len(),
        1,
        "kotlinc emits one diagnostic: {reference:?}"
    );
    assert_eq!(
        krusty, reference,
        "krusty {krusty:?}\nkotlinc {reference:?}"
    );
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
        [("main.kt", 3, 10, expected_unsafe_call("String?").as_str())]
    );
}

/// `J<String?>().get()` is `String?`. The flexible `T!` collapses when its argument is already
/// nullable, so a bare call is rejected the way kotlinc 2.4.21 rejects it.
#[test]
fn explicit_nullable_java_type_argument_rejects_an_unsafe_call_on_a_member_return() {
    const FACE: &str = "public class J<T> {\n\
        \x20   public T get() { return null; }\n\
        }\n";
    let Some((java_dir, _)) =
        common::javac_compile(&[("J.java".to_string(), FACE.to_string())], &[])
    else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = "fun main() {\n    J<String?>().get().length\n}\n";
    let result =
        common::compiler_diagnostics(&[("Return.kt", source)], std::slice::from_ref(&java_dir));
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the nullable receiver: {}",
        result.reference_stderr
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the nullable receiver: {}",
        result.krusty_stderr
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 1, "one diagnostic, got {krusty:?}");
    assert_eq!(
        reference.len(),
        1,
        "kotlinc emits one diagnostic: {reference:?}"
    );
    assert_eq!(
        krusty, reference,
        "krusty {krusty:?}\nkotlinc {reference:?}"
    );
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
        [("Return.kt", 2, 23, expected_unsafe_call("String?").as_str())]
    );
}

/// `List<E>` inside a Java SAM keeps an explicit nullable argument. `xs[0]` is `String?`.
#[test]
fn explicit_nullable_java_type_argument_rejects_an_unsafe_call_on_a_nested_list() {
    const FACE: &str = "public class J<T> {\n\
        \x20   J(F<T> f) {}\n\
        \n\
        \x20   public interface F<E> {\n\
        \x20       void foo(java.util.List<E> e);\n\
        \x20   }\n\
        }\n";
    let Some((java_dir, _)) =
        common::javac_compile(&[("J.java".to_string(), FACE.to_string())], &[])
    else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = "fun main() {\n    J<String?> { xs ->\n        xs[0].length\n    }\n}\n";
    let result =
        common::compiler_diagnostics(&[("NestedSam.kt", source)], std::slice::from_ref(&java_dir));
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the nullable receiver: {}",
        result.reference_stderr
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the nullable receiver: {}",
        result.krusty_stderr
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 1, "one diagnostic, got {krusty:?}");
    assert_eq!(
        reference.len(),
        1,
        "kotlinc emits one diagnostic: {reference:?}"
    );
    assert_eq!(
        krusty, reference,
        "krusty {krusty:?}\nkotlinc {reference:?}"
    );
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
        [(
            "NestedSam.kt",
            3,
            14,
            expected_unsafe_call("String?").as_str()
        )]
    );
}

/// `@Nullable String` stays nullable when it is the same type as the type argument. The type
/// parameter is flexible, so `a: String` fits `T = String?`; `b` does not, because it is declared
/// `@Nullable String` rather than an occurrence of `T`.
#[test]
fn nullable_parameter_beside_a_type_parameter_is_not_flexible() {
    const NULLABLE: &str = "package org.jetbrains.annotations;\n\
        import java.lang.annotation.*;\n\
        @Retention(RetentionPolicy.CLASS)\n\
        @Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, \
        ElementType.LOCAL_VARIABLE, ElementType.TYPE_USE})\n\
        public @interface Nullable { String value() default \"\"; }\n";
    const FACE: &str = "import org.jetbrains.annotations.Nullable;\n\
        public interface J<T> {\n\
        \x20   void accept(T a, @Nullable String b);\n\
        }\n";
    let Some((java_dir, _)) = common::javac_compile(
        &[
            (
                "org/jetbrains/annotations/Nullable.java".to_string(),
                NULLABLE.to_string(),
            ),
            ("J.java".to_string(), FACE.to_string()),
        ],
        &[],
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = "fun rejected(): J<String?> = J<String?> { a: String, b: String -> }\n\
                  fun accepted(): J<String?> = J<String?> { a: String, b: String? -> }\n";
    let result =
        common::compiler_diagnostics(&[("MixedSam.kt", source)], std::slice::from_ref(&java_dir));
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the non-null nullable parameter"
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the non-null nullable parameter"
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 1, "one diagnostic, got {krusty:?}");
    assert_eq!(
        reference.len(),
        1,
        "kotlinc emits one diagnostic: {reference:?}"
    );
    assert_eq!(
        krusty, reference,
        "krusty {krusty:?}\nkotlinc {reference:?}"
    );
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
        [(
            "MixedSam.kt",
            1,
            41,
            "argument type mismatch: actual type is '(String, String) -> Unit', but '(String?, String?) -> Unit' was expected."
        )]
    );
}

#[test]
fn java_sam_arguments_keep_rigid_and_platform_callback_inputs_distinct() {
    let java = [
        (
            "NonNull.java",
            "package org.checkerframework.checker.nullness.qual;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NonNull {}\n",
        ),
        (
            "Callbacks.java",
            "package sample;\n\
             import org.checkerframework.checker.nullness.qual.NonNull;\n\
             import java.util.function.*;\n\
             public interface Callbacks {\n\
                 void listen(Consumer<@NonNull String> callback);\n\
                 void listenNonNull(@NonNull Consumer<@NonNull String> callback);\n\
                 void listenPair(BiConsumer<@NonNull String, String> callback);\n\
                 void listenNonNullFlexible(@NonNull Consumer<String> callback);\n\
                 void listenFlexible(Consumer<String> callback);\n\
                 <T> void listenGeneric(T value, java.util.function.Consumer<T> callback);\n\
                 static <T> void listenStatic(T value, java.util.function.Consumer<T> callback) {}\n\
             }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java SAM fixture");
    let source = r#"import sample.Callbacks

fun attach(callbacks: Callbacks, receiver: (String) -> Unit) {
    callbacks.listen { response -> receiver(response) }
    callbacks.listenNonNull { response -> receiver(response) }
    callbacks.listenPair { first, second -> receiver(first); receiver(second) }
    callbacks.listenNonNullFlexible { response -> receiver(response) }
    callbacks.listenFlexible { response -> receiver(response) }
    callbacks.listenGeneric("inferred") { response -> receiver(response) }
    callbacks.listenGeneric<String>("explicit") { response -> receiver(response) }
    Callbacks.listenStatic("static inferred") { response -> receiver(response) }
    Callbacks.listenStatic<String>("static explicit") { response -> receiver(response) }
}
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "SamParameterChecks",
        source,
        "SamParameterChecksKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the callback fixture");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "callback checks must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}
