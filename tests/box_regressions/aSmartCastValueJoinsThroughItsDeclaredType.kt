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

fun chain(x: Throwable, y: Throwable?, z: Throwable?): Throwable {
    x as Named
    return y ?: z ?: x
}

fun stored(x: Throwable, y: Throwable?, z: Throwable?): Throwable {
    x as Named
    val result = y ?: z ?: x
    return result
}

fun branches(x: Throwable, y: Throwable, first: Boolean): Throwable {
    x as Named
    val chosen = if (first) y else x
    val subject =
        when (first) {
            true -> chosen
            false -> x
        }
    val attempted =
        try {
            x
        } catch (e: Exception) {
            subject
        }
    return attempted
}

fun nullableLeft(x: Throwable?, y: Throwable): Throwable {
    x as Named?
    return x ?: y
}

fun bothCast(x: Throwable, y: Throwable, f: Int): Throwable {
    x as Named
    val r =
        when (f) {
            1 -> y
            2 -> x
            else -> x
        }
    return r
}

fun assigned(x: Throwable, y: Throwable, f: Boolean): Throwable {
    x as Named
    var r = y
    r = if (f) x else y
    return r
}

class NamedError : RuntimeException("named"), Named

fun box(): String {
    val ok = RuntimeException("O")
    val other = RuntimeException("K")
    val result =
        elvis<Any?>(ok, null).message + branch<Any?>(other, ok, false).message +
            subject<Any?>(ok, other, true).message + attempted<Any?>(ok, other).message +
            unrelated(NamedError(), null).message
    val named = NamedError()
    val joined =
        chain(named, null, null).message + stored(named, null, ok).message +
            branches(named, ok, true).message
    if (joined != "namedOnamed") return joined
    val refused =
        nullableLeft(null, ok).message + nullableLeft(named, ok).message +
            bothCast(named, ok, 2).message + assigned(named, ok, true).message
    if (refused != "Onamednamednamed") return refused
    return if (result == "OKKOnamed") "OK" else result
}
