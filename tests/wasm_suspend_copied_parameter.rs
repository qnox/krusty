//! A regenerated anonymous object's suspend member keeps its declaration's erased parameter type
//! while its copied body reads that parameter at the substituted type.
//!
//! PLATFORM-SPECIFIC: the JVM backend still emits extra synthetic helpers for a regenerated
//! crossinline anonymous object, so this program cannot be a byte-identical shared box regression.
//! The kotlinc JVM run below is its oracle for behavior; both Wasm hosts must then answer the same.

use super::expect_wasm_box;

const SOURCE: &str = "import kotlin.coroutines.*\n\
object EmptyContinuation : Continuation<Unit> {\n\
    override val context: CoroutineContext = EmptyCoroutineContext\n\
    override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }\n\
}\n\
interface FlowCollector<T> { suspend fun emit(value: T) }\n\
interface Flow<T : Any> { suspend fun collect(collector: FlowCollector<T>) }\n\
object Source : Flow<Int> {\n\
    override suspend fun collect(collector: FlowCollector<Int>) = collector.emit(41)\n\
}\n\
suspend inline fun <T : Any> Flow<T>.collect(crossinline action: suspend (T) -> Unit): Unit =\n\
    collect(object : FlowCollector<T> {\n\
        override suspend fun emit(value: T) = action(value)\n\
    })\n\
var seen = 0\n\
suspend fun check() {\n\
    Source.collect { seen = it + 1 }\n\
}\n\
fun box(): String {\n\
    val block: suspend () -> Unit = { check() }\n\
    block.startCoroutine(EmptyContinuation)\n\
    return if (seen == 42) \"OK\" else \"FAIL: $seen\"\n\
}\n";

#[test]
fn a_copied_suspend_member_reads_its_erased_parameter_at_the_substituted_type() {
    crate::box_reference_classes::checked_box(SOURCE, "wasmSuspendCopiedParameter")
        .expect("kotlinc must run the copied suspend member program");
    expect_wasm_box(SOURCE, "wasmSuspendCopiedParameter");
}
