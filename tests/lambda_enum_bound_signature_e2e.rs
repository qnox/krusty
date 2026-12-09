//! A call-site copy of a lambda written in an inline function keeps the method result the inline
//! function's template erases its type parameter to, and signs the substituted type: kotlinc
//! regenerates the copy from the template class, so `invoke` stays `()Ljava/lang/Enum;` for
//! `E : Enum<E>` and `()Ljava/lang/Object;` for an unbounded parameter, with the argument only in
//! the generic `Signature`. A copy whose substituted result needs no cast (`Any`) keeps the
//! inlined body's own closing line entry.

use super::common;

const SOURCE: &str = r#"enum class Color { RED, GREEN }

inline fun <reified E : Enum<E>> bounded(crossinline produce: () -> E): () -> E = { produce() }

inline fun <reified T> unbounded(crossinline produce: () -> T): () -> T = { produce() }

fun useBounded(): () -> Color = bounded { Color.RED }

fun useUnbounded(): () -> String = unbounded { "x" }

fun useAny(): () -> Any = unbounded<Any> { Color.GREEN }

fun useSame(): () -> Color = unbounded<Color> { Color.GREEN }
"#;

#[test]
fn a_reified_lambda_copy_keeps_the_template_result_and_signs_the_argument() {
    common::assert_classes_identical_to_kotlinc(
        "LambdaEnumBoundSignature",
        SOURCE,
        &[
            "LambdaEnumBoundSignatureKt$useBounded$$inlined$bounded$1",
            "LambdaEnumBoundSignatureKt$useUnbounded$$inlined$unbounded$1",
            "LambdaEnumBoundSignatureKt$useAny$$inlined$unbounded$1",
            "LambdaEnumBoundSignatureKt$useSame$$inlined$unbounded$1",
        ],
    );
}
