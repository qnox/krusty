// FILE: Declaration.kt
inline fun foo(block: () -> Unit) { block() }

inline fun value(block: () -> Int): Int = block()

inline fun run2(block: () -> Unit) = block()
// FILE: Caller.kt
class A {
    val prop: Int
    constructor(arg: Boolean) {
        if (arg) {
            prop = 1
            run2 { return }
            throw RuntimeException("fail 0")
        }
        prop = 2
    }
}

fun first(values: List<Int>): Int {
    for (v in values) {
        foo { if (v > 1) return v }
    }
    return -1
}

fun box(): String {
    while (true) {
        foo { break }
        return "FAIL"
    }
    var sum = 0
    for (i in 1..10) {
        sum += value { if (i == 3) break else i }
    }
    if (sum != 3) return "sum $sum"
    if (first(listOf(1, 2, 3)) != 2) return "first"
    if (A(true).prop != 1 || A(false).prop != 2) return "prop"
    return "OK"
}
