// WITH_STDLIB
// A suspend inline function whose suspension block ignores its continuation (`_`) keeps the cast
// of that continuation kotlinc writes where the block's parameter is bound.
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

suspend inline fun <T> suspendWith(crossinline block: () -> T): T =
    suspendCoroutineUninterceptedOrReturn { _ -> block() }

fun box(): String = "OK"
