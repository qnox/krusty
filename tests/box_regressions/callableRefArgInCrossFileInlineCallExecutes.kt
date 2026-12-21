// A callable-reference argument retains its checked bound-reference adaptation when passed into
// an inline body from another source file (`callableReference/kt49526`).
// FILE: Lib.kt
inline fun <T> useRef(value: T, f: (T) -> Boolean) = f(value)
// FILE: Main.kt
fun box(): String {
    val chars = listOf('a') + "-"
    return if (useRef('a', chars::contains)) "OK" else "Fail"
}
