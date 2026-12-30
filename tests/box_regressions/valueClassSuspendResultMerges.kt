// A suspend call hands a value class over as its box. A `try` or `if` over it is one value of the
// class, and a suspend lambda returning it as `Any?` hands the box on. A `return` anywhere in the
// function hands the box back too.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class A(val held: Any?)

suspend fun made(raw: Int): V = V(raw)

suspend fun held(text: String): A = A(text)

suspend fun heldOfIf(n: Int): Any? = (if (n > 9) held("a") else A("z")).held

fun plain(text: String): A = A(text)

fun heldOfPlainIf(n: Int): Any? = (if (n > 9) plain("p") else A("q")).held

suspend fun forwarded(n: Int): V = if (n > 9) made(n) else V(5)

suspend fun forwardedReturn(n: Int): V {
    return if (n > 9) made(n) else V(6)
}

suspend fun named(text: String): S = S(text)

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

fun none(chosen: Boolean): V? = if (chosen) V(2) else null

inline suspend fun inlined(block: suspend () -> Any): Any = block()

suspend fun returnedFromCatch(n: Int): V {
    val got = try {
        if (n > 9) error("x")
        made(n)
    } catch (e: Exception) {
        return V(7)
    }
    return got
}

suspend fun returnedFromLoop(n: Int): V {
    while (true) {
        val got = try {
            if (n > 9) error("x")
            made(n)
        } catch (e: Exception) {
            break
        }
        return got
    }
    return V(33)
}

suspend fun eitherOr(n: Int): V = none(n > 9) ?: try {
    made(n)
} catch (e: Exception) {
    V(3)
}

suspend fun rawOfIf(n: Int): Any = (if (n > 9) V(4) else made(n)).raw

suspend fun rawOfTry(n: Int): Any = (try {
    if (n > 9) error("x")
    made(n)
} catch (e: Exception) {
    V(5)
}).raw

suspend fun throughInline(n: Int): Any = inlined {
    try {
        if (n > 9) error("x")
        made(n)
    } catch (e: Exception) {
        V(6)
    }
}

suspend fun propertyOfTryThenIf(n: Int): String = (try {
    named("s")
} catch (e: Exception) {
    S("k")
}).text + (if (n > 9) made(n) else V(2)).raw

suspend fun equalToIf(n: Int): Boolean = V(10) == (if (n > 9) made(n) else V(2))

suspend fun rawSuspendFirst(n: Int): Any = (if (n > 9) made(n) else V(5)).raw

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
        run { "${returnedFromCatch(1)}${returnedFromCatch(10)}" },
        run { "${returnedFromLoop(1)}${returnedFromLoop(10)}" },
        run { "${eitherOr(1)}${eitherOr(10)}" },
        run { "${rawOfIf(1)}${rawOfIf(10)}" },
        run { "${rawOfTry(1)}${rawOfTry(10)}" },
        run { "${throughInline(1)}${throughInline(10)}" },
        run { propertyOfTryThenIf(1) + propertyOfTryThenIf(10) },
        run { "${equalToIf(1)}${equalToIf(10)}" },
        run { "${rawSuspendFirst(1)}${rawSuspendFirst(10)}" },
        run { "${heldOfIf(1)}${heldOfIf(10)}${heldOfPlainIf(1)}${heldOfPlainIf(10)}" },
        run { "${forwarded(1)}${forwarded(10)}" },
        run { "${forwardedReturn(1)}${forwardedReturn(10)}" },
    ).joinToString(";")
    val want = "V(raw=1);V(raw=3);V(raw=1)V(raw=4);V(raw=1)V(raw=5);" +
        "V(raw=1)V(raw=6);V(raw=7)V(raw=10);" +
        "V(raw=1)V(raw=7);V(raw=1)V(raw=33);V(raw=1)V(raw=2);14;15;V(raw=1)V(raw=6);s2s10;falsetrue;510;" +
        "zaqp;V(raw=5)V(raw=10);V(raw=6)V(raw=10)"
    return if (got == want) "OK" else got
}
