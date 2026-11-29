class Holder {
    // Inapplicable to the String argument below, so it must not shape the lambda.
    fun choose(x: Int, block: Int.() -> Int): Int = x.block()

    val result = choose("abc") { length }
}

fun choose(x: String, block: String.() -> Int): Int = x.block()

fun box(): String {
    val result = Holder().result
    return if (result == 3) "OK" else "fail: $result"
}
