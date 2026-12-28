fun anyIf(c: Boolean, x: Long): Any = if (c) 1 else x

fun numberIf(c: Boolean): Number = if (c) 1 else 2L

fun comparableIf(c: Boolean): Comparable<*> = if (c) 1 else 2L

fun nullableNumberIf(c: Boolean): Number? = if (c) 1 else null

fun longIf(c: Boolean): Long = if (c) 1 else 2L

fun nullableLongIf(c: Boolean): Long? = if (c) 1 else 2L

fun undeclaredIf(c: Boolean) = if (c) 1 else 2L

fun anyWhen(c: Boolean, x: Long): Any = when {
    c -> 1
    else -> x
}

fun numberWhen(n: Int): Number = when (n) {
    0 -> 1
    1 -> 2L
    else -> 3.0
}

fun anyElvis(x: Long?): Any = x ?: 1

fun anyTry(c: Boolean): Any = try {
    if (c) throw IllegalStateException()
    1
} catch (e: IllegalStateException) {
    2L
}

fun name(value: Any): String? = value::class.simpleName

fun local(c: Boolean): String {
    val n: Number = if (c) 1 else 2L
    return name(n) + (n is Int)
}

fun argument(c: Boolean): String {
    fun take(value: Any): String = name(value)!!
    return take(if (c) 1 else 2L)
}

fun box(): String {
    val results = listOf(
        name(anyIf(true, 5L)),
        name(numberIf(true)),
        name(comparableIf(true)),
        name(nullableNumberIf(true)!!),
        name(longIf(true)),
        name(nullableLongIf(true)!!),
        name(undeclaredIf(true)),
        name(anyWhen(true, 5L)),
        name(numberWhen(0)),
        name(numberWhen(1)),
        name(numberWhen(2)),
        name(anyElvis(null)),
        name(anyTry(false)),
        local(true),
        argument(true),
    )
    val expected = listOf(
        "Int", "Int", "Int", "Int", "Long", "Long", "Long", "Int", "Int", "Long", "Double",
        "Int", "Long", "Inttrue", "Long",
    )
    return if (results == expected) "OK" else results.toString()
}
