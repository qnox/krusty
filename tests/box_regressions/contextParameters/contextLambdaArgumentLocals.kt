// WITH_STDLIB
// The context values a `context(...)` call passes its lambda are stored in locals of the
// lambda's own, last to first, as kotlinc's inlined stdlib body stores the arguments of its
// `invoke`; the body reads them from those locals, not from the callee's argument locals.

fun use(x: Int, y: String): String = y + x

context(x: Int, y: String)
fun usec(): String = use(x, y)

fun box(): String {
    val result = context(1, "K") { usec() }
    return if (result == "K1") "OK" else result
}
