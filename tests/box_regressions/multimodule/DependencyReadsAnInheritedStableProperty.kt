// A library's final class reads a property it inherits (`open val length`, which the class does
// not override) after a null test of it. kotlinc smart casts the read, so the body states the bare
// getter where a non-null value is expected, and the consumer lowers it from the library's KLIB.
// MODULE: lib
abstract class Consumer(open val length: Int?, val name: String)

class DigitsConsumer(minLength: Int?, maxLength: Int?, name: String) :
    Consumer(if (minLength == maxLength) minLength else null, name) {
    init {
        require(length == null || length in 1..9) { "Invalid length for $name: $length" }
    }

    fun describe(): String = if (length != null) "$name:${length + 1}" else "$name:any"
}

fun fixed(): String = DigitsConsumer(3, 3, "a").describe()

fun variable(): String = DigitsConsumer(1, 2, "b").describe()

// MODULE: main(lib)
fun box(): String {
    if (fixed() != "a:4") return "fixed: ${fixed()}"
    if (variable() != "b:any") return "variable: ${variable()}"
    return "OK"
}
