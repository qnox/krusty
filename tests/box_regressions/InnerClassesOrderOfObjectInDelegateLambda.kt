// WITH_STDLIB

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

object Ob {
    val z by lazy {
        object : Auth() {
            override fun password() = "a"
        }
    }

    fun a(): Auth = object : Auth() {
        override fun password() = "b"
    }
}

class WithCompanion {
    companion object {
        val c by lazy {
            object : Auth() {
                override fun password() = "c"
            }
        }
    }

    fun a(): Auth = object : Auth() {
        override fun password() = "d"
    }
}

fun box(): String {
    var result = "fail"
    suspend { Outbox("O").send("K") }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    val extras = Ob.z.password() + Ob.a().password() + WithCompanion.c.password() + WithCompanion().a().password()
    return if (result == "OK" && extras == "abcd") "OK" else "fail: $result / $extras"
}
