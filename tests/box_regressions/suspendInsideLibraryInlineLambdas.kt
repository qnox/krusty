// WITH_STDLIB
// A suspend call in the lambda of a library inline function that does not suspend itself: kotlinc's
// method inliner places the lambda in the caller, and its coroutine transformer builds the caller's
// one machine over the inlined bytecode, a state per suspension in the loop or block it runs in.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

var log = ""

suspend fun note(tag: String) {
    log += tag
}

suspend fun repeated(): Int {
    repeat(2) { note("r$it") }
    return 1
}

suspend fun eachElement(tags: List<String>): Int {
    tags.forEach { note(it) }
    return tags.size
}

suspend fun inBlock(): String = run {
    note("b")
    "block"
}

fun launch(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var sum = 0
    var block = ""
    launch {
        sum = repeated() + eachElement(listOf("x", "y"))
        block = inBlock()
    }
    if (sum != 3) return "sum $sum"
    if (block != "block") return "block $block"
    if (log != "r0r1xyb") return "log $log"
    return "OK"
}
