// The last call of a lambda whose result is coerced to `Unit` fixes its own result formal to
// `Unit` when only lambda results constrain it: the inner lambda's value is dropped inside the
// inlined body, not after it.
inline fun <T> wrap(block: () -> T): T = block()

fun <T> plain(block: () -> T): T = block()

fun unitTail(items: MutableList<String>, item: String) {
    val removeOne: () -> Unit = { wrap { items.remove(item) } }
    val removeTwice: () -> Unit = { wrap { wrap { items.remove(item) } } }
    val notInlined: () -> Unit = { plain { items.remove(item) } }
    removeOne()
    removeTwice()
    notInlined()
}

// A nullable result formal is constrained by the lambda's own value, not coerced to `Unit`.
inline fun <T : Any> nul(a: () -> T?): T? = a()

fun run0(f: () -> Unit) {
    f()
}

class Sized {
    fun rm(s: String) = s.length
}

fun nullableTail(s: Sized) {
    run0 { nul { s.rm("b") } }
    run0 { nul { if (s.rm("a") == 1) null else "x" } }
}

// An anonymous function states its own result, which constrains the formal: the call keeps that
// result rather than taking `Unit` from the coerced tail.
fun <T> either(first: () -> T, second: () -> T): T = first().also { second() }

fun anonymousFunctionTail(sink: MutableList<String>) {
    val coerced: () -> Unit = { either({ sink.add("lambda") }, fun(): Boolean = sink.add("function")) }
    coerced()
}

fun box(): String {
    val sink = mutableListOf<String>()
    anonymousFunctionTail(sink)
    if (sink != listOf("lambda", "function")) return "Fail anonymous: $sink"

    nullableTail(Sized())
    val items = mutableListOf("a", "a", "a", "b")
    unitTail(items, "a")
    return if (items == listOf("b")) "OK" else "Fail: $items"
}
