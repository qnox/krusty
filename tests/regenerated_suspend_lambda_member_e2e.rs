//! A suspend lambda `crossinline`d into an anonymous object's suspend member runs inside the
//! object kotlinc regenerates at the call. The copy has no captured field, the facade keeps only
//! its own members, and the member binds the lambda's continuation as its `$completion`, stores the
//! invoke's operands last first (narrowing the erased argument as it reaches the top of the stack),
//! and keeps the `InlineMarker.mark(AFTER_INLINE_SUSPEND)` the `$$forInline` body wrote.
//!
//! PLATFORM-SPECIFIC: the shape is the JVM class files'. The program is not a shared box
//! regression because the Native and Wasm lanes do not yet run a suspend member reading its
//! erased parameter at the substituted type.

use super::common;

const SOURCE: &str = "import kotlin.coroutines.*\n\
object EmptyContinuation : Continuation<Unit> {\n\
\x20   override val context: CoroutineContext = EmptyCoroutineContext\n\
\x20   override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }\n\
}\n\
interface FlowCollector<T> { suspend fun emit(value: T) }\n\
interface Flow<T : Any> { suspend fun collect(collector: FlowCollector<T>) }\n\
object Source : Flow<Int> {\n\
\x20   override suspend fun collect(collector: FlowCollector<Int>) = collector.emit(41)\n\
}\n\
suspend inline fun <T : Any> Flow<T>.collect(crossinline action: suspend (T) -> Unit): Unit =\n\
\x20   collect(object : FlowCollector<T> {\n\
\x20       override suspend fun emit(value: T) = action(value)\n\
\x20   })\n\
var seen = 0\n\
suspend fun check() {\n\
\x20   Source.collect { seen = it + 1 }\n\
}\n\
fun box(): String {\n\
\x20   val block: suspend () -> Unit = { check() }\n\
\x20   block.startCoroutine(EmptyContinuation)\n\
\x20   return if (seen == 42) \"OK\" else \"FAIL: $seen\"\n\
}\n";

#[test]
fn a_regenerated_object_runs_the_spliced_suspend_lambda_as_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "CopiedSuspendMember",
        SOURCE,
        &[
            "CopiedSuspendMemberKt",
            "CopiedSuspendMemberKt$check$$inlined$collect$1",
            "CopiedSuspendMemberKt$collect$2",
            "CopiedSuspendMemberKt$collect$2$emit$1",
            "CopiedSuspendMemberKt$box$block$1",
        ],
    );
}
