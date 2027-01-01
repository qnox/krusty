// A `val` initialized with a smart-cast value has every type the value was proved to have, and a
// later test of the alias adds to them.

interface Quacks {
    fun q(): String = "q"
}

interface Inks {
    fun i(): String = "i"
}

open class S

class Both : S(), Quacks, Inks

fun testedOnBothSides(s: S): String {
    if (s !is Quacks) return "no"
    val w = s
    if (w !is Inks) return "no"
    return w.q() + w.i()
}

fun testedBefore(s: S): String {
    if (s !is Quacks) return "no"
    if (s !is Inks) return "no"
    val w = s
    return w.q() + w.i()
}

fun box(): String {
    val got = testedOnBothSides(Both()) + testedBefore(Both())
    return if (got == "qiqi") "OK" else got
}
