// A member of the declared class is called on the value itself, not on the value cast to the
// unrelated type a smart cast added, whether or not the declaration is nullable.

interface A {
    fun f(value: Any): String = "A"
}

open class K {
    fun f(value: CharSequence): String = "K"
}

class Both : K(), A

fun nullable(k: K?): String {
    k as A
    return k.f("a")
}

fun nonNull(k: K): String {
    k as A
    return k.f("a") + k.f(1)
}

fun box(): String {
    val got = nullable(Both()) + nonNull(Both())
    return if (got == "KKA") "OK" else got
}
