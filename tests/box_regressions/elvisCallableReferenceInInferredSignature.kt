fun k(p: ((String) -> Any)?) = p ?: String::length

fun b(p: (() -> Int)?, s: String) = p ?: s::length

fun box(): String {
    if (k(null)("abc") != 3) return "unbound: ${k(null)("abc")}"
    if (k { "x" }("abc") != "x") return "given"
    if (b(null, "wxyz")() != 4) return "bound: ${b(null, "wxyz")()}"
    if (b({ 9 }, "wxyz")() != 9) return "given bound"
    return "OK"
}
