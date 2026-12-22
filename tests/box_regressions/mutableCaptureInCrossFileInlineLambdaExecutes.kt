// A lambda that mutates a captured caller local keeps the shared-cell identity when its retained
// checked inline body is spliced across a file boundary.
// FILE: Lib.kt
inline fun foo(x: Int, action: (Int) -> Unit) = action(x)
// FILE: Main.kt
fun box(): String {
    var x = 23
    foo(x) { x++ }
    return if (x == 24) "OK" else "fail: $x"
}
