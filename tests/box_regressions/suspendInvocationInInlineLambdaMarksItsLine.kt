// WITH_STDLIB
import kotlin.coroutines.*

var log = ""

fun use(x: Any?, y: Any?) {
    log += "$x$y;"
}

inline fun <T> wrap(block: () -> T): T = block()

inline fun <S, T> give(s: S, block: (S) -> T): T = block(s)

suspend inline fun <T> wrapSuspending(block: suspend () -> T): T = block()

fun <T> keep(block: suspend () -> T): suspend () -> T = block

suspend fun captured(block: suspend (Int) -> String): String = wrap {
    val r = block(1)
    use(1, r)
    r
}

suspend fun discarded(block: suspend (Int) -> String) = wrap {
    block(2)
    use(2, "")
}

suspend fun explicit(block: suspend (Int) -> String) {
    val alias = block
    wrap {
        val r = alias.invoke(3)
        use(3, r)
    }
}

suspend fun nested(block: suspend (Int) -> String) {
    wrap {
        val copy = block
        wrap {
            val r = copy(4)
            use(4, r)
        }
    }
}

suspend fun (suspend (Int) -> String).receiver() = wrap {
    val r = this(5)
    use(5, r)
}

suspend fun suspendingWrap(block: suspend (Int) -> String) = wrapSuspending {
    val r = block(6)
    use(6, r)
}

suspend fun kept(block: suspend (Int) -> String) = keep {
    val r = block(7)
    use(7, r)
}

suspend fun parameter(block: suspend (Int) -> String) = give(block) { b ->
    val r = b(8)
    use(8, r)
}

class Holder(val property: suspend (Int) -> String)

suspend fun property(holder: Holder) = wrap {
    val r = holder.property(9)
    use(9, r)
}

suspend fun reassignable(block: suspend (Int) -> String) {
    var current = block
    wrap {
        val r = current(10)
        use(10, r)
    }
}

suspend inline fun inInlineFunction(noinline block: suspend (Int) -> String) = wrap {
    val r = block(11)
    use(11, r)
}

suspend fun caller(block: suspend (Int) -> String) {
    inInlineFunction(block)
}

fun box(): String {
    var result = "no result"
    val echo: suspend (Int) -> String = { "v$it" }
    val body: suspend () -> Unit = {
        captured(echo)
        discarded(echo)
        explicit(echo)
        nested(echo)
        echo.receiver()
        suspendingWrap(echo)
        kept(echo)()
        parameter(echo)
        property(Holder(echo))
        reassignable(echo)
        caller(echo)
        result = if (log == "1v1;2;3v3;4v4;5v5;6v6;7v7;8v8;9v9;10v10;11v11;") "OK" else log
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
