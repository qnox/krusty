// FILE: lib.kt
@JvmName("renamedTop")
fun top(): Int = 7

@JvmName("renamedArg")
fun withArg(x: Int): Int = x + 1

fun sameFile(): Int = top() + withArg(1)

fun viaRef(): Int {
    val r = ::top
    return r()
}

// FILE: main.kt
fun box(): String {
    if (sameFile() != 9) return "f1:" + sameFile()
    if (top() != 7) return "f2"
    if (withArg(4) != 5) return "f3"
    if (viaRef() != 7) return "f4"
    return "OK"
}
