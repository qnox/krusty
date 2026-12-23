import kotlin.contracts.*

fun interface IntSupplier {
    fun get(): Int
}

fun ordinarySibling(x: Int): Int = x + 1

fun runSupplier(supplier: IntSupplier): Int = supplier.get()

interface BoxedValue {
    fun read(): Int
}

@OptIn(ExperimentalContracts::class)
inline fun buildWithContract(seed: Int, block: () -> Int): BoxedValue {
    contract {
        callsInPlace(block, InvocationKind.EXACTLY_ONCE)
    }
    val computed = block()
    return object : BoxedValue {
        override fun read(): Int = seed + computed
    }
}

inline fun buildWithSam(seed: Int, noinline provider: () -> Int): BoxedValue {
    val converted = runSupplier(provider)
    return object : BoxedValue {
        override fun read(): Int = seed + converted
    }
}

fun box(): String {
    val a: Int
    val fromContract = buildWithContract(10) {
        a = ordinarySibling(4)
        a
    }
    if (a != 5) return "fail contract a=$a"
    if (fromContract.read() != 15) return "fail contract read=${fromContract.read()}"

    val fromSam = buildWithSam(20) { ordinarySibling(6) }
    if (fromSam.read() != 27) return "fail sam read=${fromSam.read()}"

    return "OK"
}
