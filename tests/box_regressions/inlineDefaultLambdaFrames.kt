inline fun sole(block: () -> Int = { 3 }): Int = block()

inline fun withDefaultFirst(first: Int = 1, block: () -> Int = { 3 }): Int = first + block()

inline fun two(a: () -> Int = { 1 }, b: () -> Int = { 2 }): Int = a() + b()

fun callSole(): Int = sole()

fun callWithDefaultFirst(): Int = withDefaultFirst()

fun callWithSuppliedFirst(): Int = withDefaultFirst(5)

fun callTwo(): Int = two()

fun callTwoSuppliedSecond(): Int = two(b = { 5 })

fun box(): String {
    if (callSole() != 3) return "FAIL1"
    if (callWithDefaultFirst() != 4) return "FAIL2"
    if (callWithSuppliedFirst() != 8) return "FAIL3"
    if (callTwo() != 3) return "FAIL4"
    if (callTwoSuppliedSecond() != 6) return "FAIL5"
    return "OK"
}
