// WITH_STDLIB
interface Named

fun <E> elvis(x: Throwable, y: Throwable?): Throwable {
    x as E
    return y ?: x
}

fun <E> branch(x: Throwable, y: Throwable, first: Boolean): Throwable {
    x as E
    val result = if (first) y else x
    return result
}

fun <E> subject(x: Throwable, y: Throwable, first: Boolean): Throwable {
    x as E
    val result =
        when (first) {
            true -> y
            false -> x
        }
    return result
}

fun <E> attempted(x: Throwable, y: Throwable): Throwable {
    x as E
    return try {
        x
    } catch (e: Exception) {
        y
    }
}

fun unrelated(x: Throwable, y: Throwable?): Throwable {
    x as Named
    return y ?: x
}

class NamedError : RuntimeException("named"), Named

fun box(): String {
    val ok = RuntimeException("O")
    val other = RuntimeException("K")
    val result =
        elvis<Any?>(ok, null).message + branch<Any?>(other, ok, false).message +
            subject<Any?>(ok, other, true).message + attempted<Any?>(ok, other).message +
            unrelated(NamedError(), null).message
    return if (result == "OKKOnamed") "OK" else result
}
