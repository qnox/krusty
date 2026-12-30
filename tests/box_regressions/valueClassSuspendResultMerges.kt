// A suspend call hands a value class over as its box. A `try` or `if` over it is one value of the
// class, and a suspend lambda returning it as `Any?` hands the box on.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val raw: Int)

suspend fun made(raw: Int): V = V(raw)

suspend fun triedFirst(n: Int): String {
    val got = try {
        if (n > 9) error("x")
        made(n)
    } catch (e: Exception) {
        V(4)
    }
    return "$got"
}

suspend fun triedBoth(n: Int): String {
    val got = try {
        if (n > 9) error("x")
        made(n)
    } catch (e: Exception) {
        made(5)
    }
    return "$got"
}

suspend fun triedSecond(n: Int): String {
    val got: V = try {
        if (n > 9) error("x")
        V(n)
    } catch (e: Exception) {
        made(6)
    }
    return "$got"
}

suspend fun chosen(n: Int): String {
    val got = if (n > 9) made(n) else V(7)
    return "$got"
}

fun run(body: suspend () -> Any?): String {
    var got = ""
    body.startCoroutine(Continuation(EmptyCoroutineContext) { got = "${it.getOrThrow()}" })
    return got
}

fun box(): String {
    val got = listOf(
        run { made(1) },
        run { if (made(1).raw > 0) made(3) else V(8) },
        run { triedFirst(1) + triedFirst(10) },
        run { triedBoth(1) + triedBoth(10) },
        run { triedSecond(1) + triedSecond(10) },
        run { chosen(1) + chosen(10) },
    ).joinToString(";")
    val want = "V(raw=1);V(raw=3);V(raw=1)V(raw=4);V(raw=1)V(raw=5);" +
        "V(raw=1)V(raw=6);V(raw=7)V(raw=10)"
    return if (got == want) "OK" else got
}
