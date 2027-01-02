// WITH_STDLIB
// A `super` call written in a lambda that is a class of its own reaches the member through the
// enclosing class's accessor: a suspend lambda, a lambda nested in one, and, under
// `-Xlambdas=class`, any lambda.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var pending: Continuation<Unit>? = null

suspend fun pause(): Unit = suspendCoroutineUninterceptedOrReturn { c ->
    pending = c
    COROUTINE_SUSPENDED
}

open class Base {
    open suspend fun read(): String {
        pause()
        return "s"
    }

    open fun plain(): String = "p"

    open val named: String get() = "n"
}

class Derived : Base() {
    override suspend fun read(): String {
        val suspending: suspend () -> String = { super.read() }
        return suspending()
    }

    override fun plain(): String = "override"

    override val named: String get() = "override"

    suspend fun nested(): String {
        val outer: suspend () -> String = {
            val inner: () -> String = { super.plain() + super.named }
            "" + inner()
        }
        return outer()
    }
}

class Plain : Base() {
    override fun plain(): String = "override"

    fun direct(): String {
        val read: () -> String = { super.plain() }
        return read()
    }
}

fun box(): String {
    var got = "fail"
    suspend {
        val d = Derived()
        d.read() + d.nested() + Plain().direct()
    }.startCoroutine(Continuation(EmptyCoroutineContext) { got = it.getOrThrow() })
    while (pending != null) {
        val next = pending!!
        pending = null
        next.resume(Unit)
    }
    return if (got == "spnp") "OK" else got
}
