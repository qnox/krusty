// The minimal shape: a non-generic top-level inline function called from another file.
// FILE: Lib.kt
inline fun twice(x: Int, block: (Int) -> Int): Int = block(block(x))
// FILE: Main.kt
fun box(): String {
    val r = twice(3) { it + 1 }
    return if (r == 5) "OK" else "fail: $r"
}
