// A `val` initialized with a cast value has that value's type: the declared class, stored without
// the cast, together with the type the cast proved.

interface A {
    fun f(value: Any): String = "A"
    fun g(): String = "g"
}

open class K {
    fun f(value: CharSequence): String = "K"
}

class Both : K(), A

fun takesA(value: A): String = value.g()

fun alias(k: K): String {
    k as A
    val q = k
    return q.f("s") + q.f(1) + q.g() + takesA(q)
}

fun nullableAlias(k: K?): String {
    k as A
    val q = k
    val r = q
    return r.f("s") + r.g()
}

fun checked(k: K): String {
    if (k !is A) return "no"
    val q = k
    return q.f("s") + takesA(q)
}

fun <T> subject(value: T): String =
    if (value !is Char) "no" else when (val c = value) {
        in 'A'..'Z' -> "upper " + c.code
        else -> "other"
    }

fun box(): String {
    val got = alias(Both()) + nullableAlias(Both()) + checked(Both()) + subject('B')
    return if (got == "KAggKgKgupper 66") "OK" else got
}
