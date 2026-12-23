// A non-local `return` in the lambda requires the retained inline body to splice across the source
// file boundary; it must return from `box`, not from a synthesized closure.
// FILE: Lib.kt
inline fun untilDone(x: Int, block: (Int) -> Unit): Int {
    block(x)
    return x + 1
}
// FILE: Main.kt
fun box(): String {
    var hit = 0
    untilDone(4) { hit = it; if (it == 4) return "OK" }
    return if (hit == 4) "OK" else "fail: $hit"
}
