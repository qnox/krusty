// A cast keeps the members of a type parameter's nullable bound: after `k as A`, `k` is `T & Any & A`,
// so `K`'s overload is still a candidate and is called on the value itself.

interface A {
    fun f(value: Any): String = "A"
    fun g(): String = "g"
}

open class K {
    fun f(value: CharSequence): String = "K"
    val p: String = "p"
}

class Both : K(), A

fun takes(value: K): String = value.p
fun takesA(value: A): String = value.g()

fun <T : K?> overload(k: T): String {
    k as A
    return k.f("a") + k.g() + k.p + takes(k) + takesA(k)
}

fun <T : K?> tested(k: T): String {
    if (k !is A) return "no"
    return k.f("a") + k.g() + k.p
}

fun <T : K?> aliased(k: T): String {
    k as A
    val q = k
    return q.f("a") + q.g() + takes(q)
}

fun <T> unbounded(value: T): String {
    value as A
    return value.f("a") + value.g() + takesA(value)
}

fun <T : Any> bounded(value: T): String {
    value as A
    return value.f("a") + value.g()
}

fun box(): String {
    val got = overload(Both()) + tested(Both()) + aliased(Both()) + unbounded(Both()) + bounded(Both())
    return if (got == "KgppgKgpKgpAggAg") "OK" else got
}
