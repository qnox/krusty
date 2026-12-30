//! A suspend call's value class box, merged by a `try` or `if` or handed on by a suspend lambda.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassSuspendResultMerges.kt");

#[test]
fn a_suspend_value_class_result_is_merged_and_handed_on_as_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassSuspendResultMerges",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "A",
            "S",
            "V",
            "ValueClassSuspendResultMergesKt",
            "ValueClassSuspendResultMergesKt$box$got$1",
            "ValueClassSuspendResultMergesKt$box$got$10",
            "ValueClassSuspendResultMergesKt$box$got$11",
            "ValueClassSuspendResultMergesKt$box$got$12",
            "ValueClassSuspendResultMergesKt$box$got$13",
            "ValueClassSuspendResultMergesKt$box$got$14",
            "ValueClassSuspendResultMergesKt$box$got$15",
            "ValueClassSuspendResultMergesKt$box$got$16",
            "ValueClassSuspendResultMergesKt$box$got$17",
            "ValueClassSuspendResultMergesKt$box$got$18",
            "ValueClassSuspendResultMergesKt$box$got$2",
            "ValueClassSuspendResultMergesKt$box$got$3",
            "ValueClassSuspendResultMergesKt$box$got$4",
            "ValueClassSuspendResultMergesKt$box$got$5",
            "ValueClassSuspendResultMergesKt$box$got$6",
            "ValueClassSuspendResultMergesKt$box$got$7",
            "ValueClassSuspendResultMergesKt$box$got$8",
            "ValueClassSuspendResultMergesKt$box$got$9",
            "ValueClassSuspendResultMergesKt$chosen$1",
            "ValueClassSuspendResultMergesKt$eitherOr$1",
            "ValueClassSuspendResultMergesKt$equalToIf$1",
            "ValueClassSuspendResultMergesKt$heldOfIf$1",
            "ValueClassSuspendResultMergesKt$propertyOfTryThenIf$1",
            "ValueClassSuspendResultMergesKt$rawOfIf$1",
            "ValueClassSuspendResultMergesKt$rawSuspendFirst$1",
            "ValueClassSuspendResultMergesKt$rawOfTry$1",
            "ValueClassSuspendResultMergesKt$returnedFromCatch$1",
            "ValueClassSuspendResultMergesKt$returnedFromLoop$1",
            "ValueClassSuspendResultMergesKt$run$$inlined$Continuation$1",
            "ValueClassSuspendResultMergesKt$throughInline$1",
            "ValueClassSuspendResultMergesKt$triedBoth$1",
            "ValueClassSuspendResultMergesKt$triedFirst$1",
            "ValueClassSuspendResultMergesKt$triedSecond$1",
        ],
    );
}

/// The same merge leaving a generic inline function. Run only: kotlinc boxes such a lambda's result
/// before the inline frame's closing `nop` and krusty after it, with or without a suspend call.
#[test]
fn a_merged_value_class_leaving_a_generic_suspend_inline_function_is_boxed() {
    common::expect_box_ok_with_stdlib(
        r#"
import kotlin.coroutines.*

@JvmInline
value class V(val raw: Int)

suspend fun made(raw: Int): V = V(raw)

inline suspend fun <T> passed(block: suspend () -> T): T = block()

suspend fun tried(n: Int): Any = passed {
    try {
        if (n > 9) error("x")
        made(n)
    } catch (e: Exception) {
        V(8)
    }
}

suspend fun chosen(n: Int): Any = passed { if (n > 9) V(4) else made(n) }

fun box(): String {
    var got = ""
    val body: suspend () -> Unit = {
        got = "${tried(1)}${tried(10)}${chosen(1)}${chosen(10)}"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (got == "V(raw=1)V(raw=8)V(raw=1)V(raw=4)") "OK" else got
}
"#,
        "ValueClassSuspendGenericInline",
    );
}
