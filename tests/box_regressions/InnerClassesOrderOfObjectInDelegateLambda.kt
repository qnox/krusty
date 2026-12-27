// WITH_STDLIB
// TARGET_BACKEND: JVM

import kotlin.coroutines.*

abstract class Auth {
    abstract fun password(): String
}

suspend fun <T> inContext(block: suspend () -> T): T = block()

class Outbox(val secret: String) {
    private val zeta: Auth by lazy {
        object : Auth() {
            override fun password() = secret
        }
    }

    suspend fun send(to: String) = inContext { zeta.password() + to }

    fun alpha(): Auth = object : Auth() {
        override fun password() = secret
    }
}

fun box(): String {
    var result = "fail"
    suspend { Outbox("O").send("K") }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return result
}
