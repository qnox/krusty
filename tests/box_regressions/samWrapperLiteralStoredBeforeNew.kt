// A lambda literal converted to a fun interface through a wrapper class (a contravariantly
// projected slot of an unbounded type parameter) is evaluated into a local before the wrapper is
// constructed, whether or not the literal captures.
fun interface Plain<T> { fun accept(t: T) }

class Holder<T>(private val value: T) {
    fun check(consumer: Plain<in T>) { consumer.accept(value) }
}

fun box(): String {
    var seen = ""
    Holder("O").check { seen += "O" }
    Holder("K").check { seen += "K" }
    var length = 0
    Holder("12").check { length = it.length }
    return if (length == 2) seen else "fail: $length"
}
