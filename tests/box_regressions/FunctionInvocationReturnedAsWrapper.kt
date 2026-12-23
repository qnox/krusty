inline fun deferred(crossinline action: () -> Int): () -> Int = { action() }

inline fun counter(crossinline action: () -> Int): () -> Int = object : () -> Int {
    override fun invoke(): Int = action()
}

fun box(): String {
    val first = deferred { 40 + 2 }
    val second = counter { 7 * 6 }
    return if (first() == 42 && second() == 42) "OK" else "fail: ${first()} ${second()}"
}
