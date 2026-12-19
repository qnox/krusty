// A sibling whose type argument is written fixes the open constructor's formal through the
// conditional's common supertype, as a statement and as a value, for `if` and `when`.

class D<T>(val n: Int)

fun box(): String {
    val flag = "".isEmpty()
    if (flag) D(1) else D<String>(2)
    val fromIf = if (flag) D(3) else D<String>(4)
    val fromWhen = when (flag) { true -> D<String>(5); else -> D(6) }
    return if (fromIf.n == 3 && fromWhen.n == 5) "OK" else "FAIL"
}
