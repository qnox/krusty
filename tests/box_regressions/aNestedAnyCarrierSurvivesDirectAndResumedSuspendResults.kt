// A concrete value class over another value class shares the innermost carrier. Its property read
// is not an erased generic slot: both a synchronously completed suspend call and a resumed call
// must hand the raw `Any` carrier through without casting it to the inner value-class box.

import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION value class Inner(val value: Any)
OPTIONAL_JVM_INLINE_ANNOTATION value class Outer(val inner: Inner)

var parked: Continuation<Any?>? = null

@Suppress("UNCHECKED_CAST")
suspend fun <T> park(): T = suspendCoroutine { parked = it as Continuation<Any?> }
suspend fun <T> pass(value: T): T = value
suspend fun direct(): Outer = pass(Outer(Inner("OK")))
suspend fun resumed(): Outer = pass(Outer(park<Inner>()))

fun box(): String {
    var result: Any = "fail direct"
    val done = Continuation<Unit>(EmptyCoroutineContext) { it.getOrThrow() }

    suspend { result = direct().inner.value }.startCoroutine(done)
    if (result != "OK") return "fail direct: $result"

    result = "fail resumed"
    suspend { result = resumed().inner.value }.startCoroutine(done)
    parked!!.resume(Inner("OK"))
    return result as String
}
