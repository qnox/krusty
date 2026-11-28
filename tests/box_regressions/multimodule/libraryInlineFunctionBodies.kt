// MODULE: lib
// A library's public inline functions are inlined at their call sites, as kotlinc does, so a
// lambda passed to one may return non-locally from its caller, with a value or with Unit. A type
// parameter bounded by itself (`T : Comparable<T>`) or by an interface and a class reads as its
// erasure: the class bound, whichever is written first.
class Reader(private val text: String) {
    fun readAll(): String = text
}

inline fun <T> read(path: String, action: Reader.() -> T): T = Reader(path).action()

inline fun <T> twice(action: () -> T): T {
    action()
    return action()
}

inline fun <T : CharSequence> measured(value: T, measure: (T) -> Int): Int = measure(value)

inline fun <T : Comparable<T>> larger(a: T, b: T): T = if (a >= b) a else b

interface Marker

open class Base(val name: String)

class Named(val label: String) : Base(label), Marker

inline fun <T> describe(value: T, describe: (T) -> String): String where T : Marker, T : Base =
    describe(value) + value.name

// MODULE: main(lib)
fun firstRead(): String {
    read("O") {
        return readAll() + "K"
    }
}

fun stopEarly(log: StringBuilder) {
    twice {
        log.append("before")
        return
    }
}

fun box(): String {
    val value = firstRead()
    if (value != "OK") return "value: $value"
    val log = StringBuilder()
    stopEarly(log)
    if (log.toString() != "before") return "unit: $log"
    var count = 0
    val result = twice { ++count }
    if (result != 2) return "twice: $result"
    if (measured("four") { it.length } != 4) return "measured"
    if (larger(3, 7) != 7) return "larger"
    if (larger("b", "a") != "b") return "larger string"
    if (describe(Named("K")) { "O" } != "OK") return "describe"
    return "OK"
}
