//! A Java SAM constructor accepts an explicit lambda parameter that drops `?` from the expected
//! parameter, or names a non-null supertype of it. A Kotlin fun interface keeps the `?`, and an
//! unrelated parameter builds the SAM from that parameter instead of the expected instantiation.

use super::common;
use super::diagnostics_parity_support::errors;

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
