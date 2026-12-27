// WITH_STDLIB

import kotlin.coroutines.*

class V(val s: String) { fun asString() = s }

class M(val m: Map<String, V>) {
    operator fun get(k: String): V? = m[k]
}

private suspend fun M.resolveString(key: String, resolve: suspend (V) -> V): String {
    val raw = this[key] ?: error("missing: $key")
    return resolve(raw).asString()
}

suspend fun resolveA(m: M) = m.resolveString("a") { it }

fun box(): String {
    var result = "fail"
    suspend { resolveA(M(mapOf("a" to V("OK")))) }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "OK" && plain() == "OK") "OK" else "fail"
}

// A plain function keeps both rows of the same shape.
private fun plainResolve(m: M, key: String): String {
    val raw = m[key] ?: error("missing: $key")
    return raw.asString()
}

fun plain(): String = plainResolve(M(mapOf("a" to V("OK"))), "a")
