fun k(p: ((String) -> Any)?) = p ?: String::length

fun b(p: (() -> Int)?, s: String) = p ?: s::length

class C {
    fun value() = 1
}

fun anyLeft(x: Any?, c: C) = x ?: c::value

fun anyLeftUnbound(x: Any?) = x ?: String::length

fun box(): String {
    if (anyLeft("left", C()) != "left") return "any left"
    if ((anyLeft(null, C()) as () -> Int)() != 1) return "any right"
    if ((anyLeftUnbound(null) as (String) -> Int)("abcd") != 4) return "any unbound"

    if (k(null)("abc") != 3) return "unbound: ${k(null)("abc")}"
    if (k { "x" }("abc") != "x") return "given"
    if (b(null, "wxyz")() != 4) return "bound: ${b(null, "wxyz")()}"
    if (b({ 9 }, "wxyz")() != 9) return "given bound"
    return "OK"
}
