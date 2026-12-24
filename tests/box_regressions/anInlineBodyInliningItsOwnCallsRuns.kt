// FILE: lib.kt
inline fun plusThree(x: Int): Int {
    return x + 3
}

inline fun plusTwo(x: Int): Int {
    return x + 2
}

inline fun plusTwoAgain(x: Int): Int {
    return plusTwo(x)
}

inline fun chained(x: Int): Int {
    return plusTwoAgain(x) * plusThree(x)
}
// FILE: main.kt
fun compute(x: Int): Int {
    return plusTwoAgain(x) + plusThree(x) + chained(x)
}

fun box(): String = if (compute(2) == 29) "OK" else "fail ${compute(2)}"
