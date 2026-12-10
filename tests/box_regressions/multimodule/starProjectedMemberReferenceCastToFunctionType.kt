// WITH_STDLIB
// A dependency getter that passes an unbound reference to a protected member of its own generic
// class, written on the star-projected class and cast to a function type, as kotlinx.coroutines'
// BufferedChannel.onSend does with `BufferedChannel<*>::registerSelectForSend as RegistrationFunction`
// (reached from `Channel<Int>(4)`).
// MODULE: lib
// FILE: lib.kt

typealias RegistrationFunction = (clauseObject: Any, select: Any, param: Any?) -> Unit

class Clause(val clauseObject: Any, val regFunc: RegistrationFunction)

open class Chan<E> {
    var last: Any? = null

    @Suppress("UNCHECKED_CAST")
    val onSend: Clause
        get() = Clause(this, Chan<*>::registerSelectForSend as RegistrationFunction)

    protected open fun registerSelectForSend(select: Any, element: Any?) {
        last = element
    }
}

fun send(value: Any?): Any? {
    val chan = Chan<Int>()
    val clause = chan.onSend
    clause.regFunc(clause.clauseObject, "select", value)
    return chan.last
}

// MODULE: main(lib)
// FILE: main.kt

fun box(): String = send("OK") as String
