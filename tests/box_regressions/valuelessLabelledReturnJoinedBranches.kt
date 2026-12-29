// The last value beside a valueless `return@label` is a `try` or `when` whose branches are still
// open, so the lambda is `Any`.
inline fun <T> il(b: () -> T): T = b()
fun <T> id(t: T): T = t

fun tried(s: Boolean) = il { if (s) return@il; try { id(1) } catch (e: Exception) { 2 } }
fun picked(s: Boolean) = il { if (s) return@il; when { s -> id(1); else -> id("a") } }

fun box(): String {
    for (s in listOf(true, false)) {
        if (tried(s) != Unit) return "fail tried"
        if (picked(s) != Unit) return "fail picked"
    }
    return "OK"
}
