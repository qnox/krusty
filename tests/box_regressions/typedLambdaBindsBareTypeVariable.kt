// A lambda with declared parameter types passed for a bare type variable binds that variable to its
// function type once the lambda is analysed, for constructors, extension calls and member calls.
class Box<T>(val v: T)

fun <T> Box<T>.unwrap(): T = v

fun <T> Int.keep(x: T): T = x

class Holder {
    fun <T> keep(v: T): T = v
}

fun box(): String {
    val p = Pair(1, { y: Int -> y + 1 })
    if (p.second(2) != 3) return "fail pair"
    val q = 1 to { y: Int -> y * 2 }
    if (q.second(4) != 8) return "fail to"
    val r = 1.to({ y: Int -> y - 1 })
    if (r.second(4) != 3) return "fail to call"
    val b = Box({ y: Int -> y + 10 })
    if (b.v(1) != 11) return "fail box"
    if (b.unwrap()(2) != 12) return "fail extension"
    val k = Holder().keep({ y: Int -> y + 100 })
    if (k(1) != 101) return "fail member"
    val s = Result.success({ y: Int -> y + 5 })
    if (s.getOrThrow()(1) != 6) return "fail result"
    val fixed = 1.keep<(Int) -> Int> { it + 1 }
    if (fixed(1) != 2) return "fail explicit extension"
    val fixedBox = Box<(Int) -> Int> { it + 2 }
    if (fixedBox.v(1) != 3) return "fail explicit constructor"
    return "OK"
}
