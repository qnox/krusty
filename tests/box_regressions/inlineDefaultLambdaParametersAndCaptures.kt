inline fun mapped(x: Int, f: (Int) -> Int = { it + 1 }): Int = f(x)

inline fun scaled(x: Int, f: () -> Int = { x * 2 }): Int = f() + x

inline fun both(x: Int, f: (Int) -> Int = { it * x }): Int = f(x + 1)

fun callMapped(): Int = mapped(2)

fun callMappedSupplied(): Int = mapped(2) { it * 10 }

fun callScaled(): Int = scaled(3)

fun callBoth(): Int = both(4)

fun box(): String {
    if (callMapped() != 3) return "FAIL1"
    if (callMappedSupplied() != 20) return "FAIL2"
    if (callScaled() != 9) return "FAIL3"
    if (callBoth() != 20) return "FAIL4"
    return "OK"
}
