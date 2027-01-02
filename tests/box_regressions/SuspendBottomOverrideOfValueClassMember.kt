// WITH_STDLIB
// A `suspend` override returning `Nothing?` answers to the name the overridden member takes from
// its value-class result, so a call through the supertype reaches the override.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)

open class Base {
    open suspend fun held(x: V): V? = x
    open suspend fun library(x: Result<String>): Result<String>? = x
}

class O : Base() {
    override suspend fun held(x: V) = null
    override suspend fun library(x: Result<String>) = null
}

fun box(): String {
    var got = ""
    suspend {
        val base: Base = O()
        got = "${base.held(V("a"))};${base.library(Result.success("a"))}"
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (got == "null;null") "OK" else got
}
