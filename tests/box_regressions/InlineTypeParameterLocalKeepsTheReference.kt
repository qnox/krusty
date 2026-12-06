// An inlined function's local of a non-reified type parameter holds the value it was given, as
// kotlinc keeps that local erased: a boxed Int stays the same reference.
class Cell(var v: Any?)

@Suppress("UNCHECKED_CAST")
inline fun <T> Cell.keeps(f: (T) -> T): Boolean {
    val cur = v as T
    f(cur)
    return v === (cur as Any?)
}

@Suppress("UNCHECKED_CAST")
inline fun <T> Cell.replaces(f: (T) -> T): Boolean {
    val cur = v as T
    val next = f(cur)
    v = next
    return v === (next as Any?)
}

fun box(): String {
    val c = Cell(1000 + "".length)
    if (!c.keeps<Int> { it + 1 }) return "fail: kept identity"
    if (!c.replaces<Int> { it + 1 }) return "fail: replaced identity"
    if (c.v != 1001) return "fail: ${c.v}"
    return "OK"
}
