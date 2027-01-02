// A method type parameter bounded by the classifier's own (`<R : T> resume(value: R)`) makes the
// argument evidence for the builder variable `T`, in a body and in an inferred return type.
class Cont<in T> {
    var got: Any? = null

    fun <R : T> resume(value: R) {
        got = value
    }
}

inline fun <T> suspended(block: (Cont<T>) -> Unit): T {
    val cont = Cont<T>()
    block(cont)
    @Suppress("UNCHECKED_CAST")
    return cont.got as T
}

// A bound that names no builder variable only limits the value: it must not widen `T` to `Any?`.
class Basket<T> {
    private val kept = mutableListOf<T>()

    fun values(): List<T> = kept

    fun <R : List<Any?>> inspect(value: R) {}

    fun put(value: T) {
        kept.add(value)
    }
}

fun <T> filled(block: Basket<T>.() -> Unit): Basket<T> = Basket<T>().apply(block)

private fun inspected() = filled {
    inspect(values())
    put("")
}

class Channel<E>(private val item: E) {
    private fun inferred() = suspended { cont -> cont.resume(item) }

    fun fromInferredReturn(): E = inferred()

    fun fromLocal(): E {
        val value = suspended { cont -> cont.resume(item) }
        return value
    }
}

fun box(): String {
    val first = Channel("O").fromInferredReturn()
    val second = Channel("K").fromLocal()
    val basket: Basket<String> = inspected()
    return first + second + basket.values()[0]
}
