// A lambda parameter whose implementation takes the erased `Object` (a fun interface slot of a
// contravariantly projected type parameter) is cast back to its declared type where a
// concatenation appends it, as a variable read of that type is.
fun interface Plain<T> { fun accept(t: T) }

class Holder<T>(private val value: T) {
    fun check(consumer: Plain<in T>) { consumer.accept(value) }
}

fun box(): String {
    var plus = ""
    var assign = ""
    var template = ""
    Holder("O").check { plus = plus + it + "!" }
    Holder("K").check { assign += it }
    Holder("L").check { template = "$template$it" }
    return if (plus == "O!" && assign == "K" && template == "L") "OK" else "fail: $plus $assign $template"
}
