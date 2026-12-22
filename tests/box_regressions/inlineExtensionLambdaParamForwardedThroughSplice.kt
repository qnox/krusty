// A lambda PARAM passed through as another inline fn's lambda argument: inside the emitted
// static the parameter is a runtime closure value — the splice invokes it, never re-splices it.
// FILE: Lib.kt
inline fun <T, R> T.mapTwice(f: (T) -> R, g: (R) -> R): R = g(f(this))
inline fun <T, R> T.runMapped(f: (T) -> R): R = mapTwice(f, { it })
// FILE: Main.kt
fun box(): String {
    val r = 20.runMapped { it + 1 }
    return if (r == 21) "OK" else "fail: $r"
}
