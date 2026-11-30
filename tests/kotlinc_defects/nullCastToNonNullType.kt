interface Shape

fun asShape(value: Any?): Shape = value as Shape

// An array of a non-null type that an unchecked cast let a `null` into.
fun <T> Array<T>.grown(): Array<T> = copyOf(size + 1) as Array<T>

// A holder whose generic result hands back its null as a `T`.
class Holder<T>(private val value: Any?) {
    fun get(): T = value as T
}

fun rejection(read: () -> Any): String = try {
    read()
    "accepted"
} catch (e: NullPointerException) {
    "null pointer"
} catch (e: ClassCastException) {
    "class cast"
}

fun box(): String {
    val grown = arrayOf("a").grown()
    val element = try {
        if (grown[1] == null) "read null" else "read value"
    } catch (e: ClassCastException) {
        "class cast"
    }
    val held = rejection {
        val text: CharSequence = Holder<CharSequence>(null).get()
        "held"
    }
    return rejection { asShape(null) } + ", " + element + ", " + held
}
