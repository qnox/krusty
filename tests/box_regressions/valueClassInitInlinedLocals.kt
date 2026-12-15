OPTIONAL_JVM_INLINE_ANNOTATION
value class Positive(val amount: Int) {
    init {
        require(amount > 0) { "not positive" }
    }
}

fun positive(amount: Int): Int = try {
    Positive(amount).amount
} catch (e: IllegalArgumentException) {
    -1
}

fun box(): String {
    if (positive(5) != 5) return "positive"
    if (positive(-5) != -1) return "init skipped"
    return "OK"
}
