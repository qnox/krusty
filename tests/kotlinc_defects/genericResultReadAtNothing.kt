inline fun <T> inlined(value: Any?): T = value as T

fun <T> erased(value: Any?): T = value as T

class Held<T>(private val value: Any?) {
    fun get(): T = value as T
}

fun outcome(block: () -> Any?): String =
    try {
        "value " + block()
    } catch (e: ClassCastException) {
        "cast"
    }

fun box(): String {
    val one: Any? = 1
    val none: Any? = null
    return listOf(
        outcome { inlined<Nothing?>(one) },
        outcome { erased<Nothing?>(one) },
        outcome { Held<Nothing?>(one).get() },
        outcome { erased<Nothing?>(one); 2 },
        outcome { inlined<Nothing?>(one); 3 },
        outcome { val kept: Any? = erased<Nothing?>(one); kept },
        outcome { erased<Nothing?>(none) },
        outcome { inlined<Nothing?>(none) },
    ).joinToString()
}
