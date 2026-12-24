class Holder {
    // Inapplicable to the String argument below, so it must not shape the lambda.
    fun choose(x: Int, block: Int.() -> Int): Int = x.block()

    // Rejected by the single explicit type argument below, for the same reason.
    fun <T, U> pick(block: Int.() -> Int): Int = 1.block()

    // Generic: T is inferred from the argument and violates this bound, so it is inapplicable.
    fun <T : Number> bounded(x: T, block: T.() -> Int): Int = x.block()

    val result = choose("abc") { length }
    val bound = bounded("abcd") { length }
    val picked = pick<String> { length }
}

fun choose(x: String, block: String.() -> Int): Int = x.block()

fun <T> pick(block: String.() -> Int): Int = "ab".block()

fun <T : CharSequence> bounded(x: T, block: T.() -> Int): Int = x.block()

fun box(): String {
    val holder = Holder()
    if (holder.result != 3) return "fail result: ${holder.result}"
    if (holder.picked != 2) return "fail picked: ${holder.picked}"
    if (holder.bound != 4) return "fail bound: ${holder.bound}"
    return "OK"
}
