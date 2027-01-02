import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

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

// `try` is the one conditional whose literal arm still adapts to its sibling under a declared `Any`:
// kotlinc types this as `Long`, so the result stays `Long` and nobody should make it follow `if`.
fun anyTry(c: Boolean): Any = try {
    if (c) throw IllegalStateException()
    1
} catch (e: IllegalStateException) {
    2L
}

fun <T> runLambda(block: suspend () -> T): T {
    var outcome: Any? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it.getOrThrow() })
    @Suppress("UNCHECKED_CAST")
    return outcome as T
}

suspend fun later(): List<String> = listOf("a")

fun suspendAnyTail(c: Boolean): Any = runLambda<Any> { if (c) 1 else 2L }

fun suspendListTail(c: Boolean): List<String> = runLambda { if (c) later() else emptyList() }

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
        name(suspendAnyTail(true)),
        suspendListTail(true).toString(),
        suspendListTail(false).toString(),
    )
    val expected = listOf(
        "Int", "Int", "Int", "Int", "Long", "Long", "Long", "Int", "Int", "Long", "Double",
        "Int", "Long", "Inttrue", "Long", "Long", "[a]", "[]",
    )
    return if (results == expected) "OK" else results.toString()
}
