// A bare generic classifier after `is` or `as` takes its arguments from the operand, also when
// the operand's type is written with that classifier's own type parameter.

interface Sink<T> {
    fun accept(value: T): String
}

class Forward<T>(private val next: Sink<T>, private val first: T) : Sink<T> by next {
    fun run(): String {
        if (next is Forward) return next.run()
        return accept(first)
    }

    fun inner(): T {
        val forwarded = next as Forward
        return forwarded.first
    }
}

class Echo : Sink<String> {
    override fun accept(value: String): String = value
}

fun box(): String {
    val chain = Forward(Forward(Echo(), "OK"), "no")
    return if (chain.inner() == "OK") chain.run() else "no"
}
