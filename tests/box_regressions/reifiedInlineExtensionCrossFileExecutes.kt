// A reified inline extension with a function parameter specializes through its retained checked
// body at a sibling-file call site.
// FILE: Lib.kt
inline fun <reified T> T.check(f: () -> Unit): Boolean = this is T
// FILE: Main.kt
fun box(): String = if (1.check { }) "OK" else "fail"
