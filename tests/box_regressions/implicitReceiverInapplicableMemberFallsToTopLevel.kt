class Holder {
    // Inapplicable to the String argument below, so it must not shape the lambda.
    fun choose(x: Int, block: Int.() -> Int): Int = x.block()

    // Rejected by the single explicit type argument below, for the same reason.
    fun <T, U> pick(block: Int.() -> Int): Int = 1.block()

    val result = choose("abc") { length }
    val picked = pick<String> { length }
}

fun choose(x: String, block: String.() -> Int): Int = x.block()

fun <T> pick(block: String.() -> Int): Int = "ab".block()

fun box(): String {
    val holder = Holder()
    if (holder.result != 3) return "fail result: ${holder.result}"
    if (holder.picked != 2) return "fail picked: ${holder.picked}"
    return "OK"
}
