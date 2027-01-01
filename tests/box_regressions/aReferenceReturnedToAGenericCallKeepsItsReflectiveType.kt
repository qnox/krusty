// WITH_STDLIB
// A call's expected type only bounds the result of its lambda, so a reference the lambda returns
// stays the reflective object it is.

fun <R> give(block: () -> R): R = block()

fun length(value: String) = value.length

class Counter(private val base: Int) {
    fun plus(value: String) = base + value.length

    fun handler(): (String) -> Int = give { ::plus }
}

fun take(handler: (String) -> Int) = handler("four")

fun declared(): Int {
    val handler: (String) -> Int = give { ::length }
    return handler("ab")
}

fun nested(): Int {
    val handler: (String) -> Int = give { give { ::length } }
    return handler("abc")
}

fun viaRun(): (String) -> Int = run { ::length }

fun box(): String {
    val result =
        "${declared()}${nested()}${take(give { ::length })}${take(Counter(1).handler())}${viaRun()("a")}"
    return if (result == "23451") "OK" else result
}
