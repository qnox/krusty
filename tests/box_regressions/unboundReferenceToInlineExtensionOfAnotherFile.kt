// An unbound reference to an inline generic extension another file declares: the receiver is the
// reference's first argument, and the function value is read where it lives.
// FILE: Lib.kt
inline fun <T> T.tag(f: () -> String): String = f()

// FILE: Main.kt
fun box(): String {
    val g: (String, () -> String) -> String = String::tag
    return g("x") { "OK" }
}
