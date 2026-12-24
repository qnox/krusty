// LANGUAGE: +ContextParameters +CallableReferencesToContextual

context(a: String, b: Int)
fun target(suffix: String): String = a + b + suffix

context(a: String)
fun bound(suffix: String): String = a + suffix

inline fun capture(crossinline f: (String) -> String): () -> String = { f("K") }

inline fun captureTwice(crossinline f: (String) -> String): () -> String {
    val first = { f("1") }
    return { first() + f("2") }
}

context(a: String, b: Int)
fun two(): String {
    val deferred = capture(::target)
    if (deferred() != "O7K") return "FAIL 1: ${deferred()}"

    val twice = captureTwice(::target)
    if (twice() != "O71O72") return "FAIL 2: ${twice()}"
    return "OK"
}

context(a: String)
fun one(): String {
    val deferred = capture(::bound)
    if (deferred() != "XK") return "FAIL 3: ${deferred()}"
    return "OK"
}

fun box(): String {
    val first = context("O", 7) { two() }
    if (first != "OK") return first
    return context("X") { one() }
}
