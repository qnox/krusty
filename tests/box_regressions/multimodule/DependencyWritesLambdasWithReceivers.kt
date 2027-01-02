// A library's functions use lambdas with a receiver: `run`, `with` and `apply` inside a member and
// a top-level function, and an inline function that takes a lambda with a receiver. The library is
// written as a KLIB whose bodies a consumer links.
// MODULE: lib
class Counter(private val start: Int) {
    var steps = 0

    fun next(): Int = run { start + ++steps }

    fun twice(): Int = with(this) { steps * 2 }

    fun reset(): Counter = apply { steps = 0 }
}

fun describe(text: String): Int = text.run { length + 1 }

inline fun <T, R> T.into(block: T.() -> R): R = block()

fun doubled(value: Int): Int = value.into { this * 2 }

// MODULE: main(lib)
fun box(): String {
    val counter = Counter(10)
    if (counter.next() != 11) return "next 1"
    if (counter.next() != 12) return "next 2"
    if (counter.twice() != 4) return "twice: ${counter.twice()}"
    if (counter.reset().next() != 11) return "reset"
    if (describe("abc") != 4) return "describe: ${describe("abc")}"
    if (doubled(21) != 42) return "doubled: ${doubled(21)}"
    if ("xy".into { length } != 2) return "into"
    return "OK"
}
