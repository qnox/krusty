// A reference operand evaluated before an inline call is spilled around it and restored under the
// call's reference result with a `swap`. The result and the restored operand are both references,
// so kotlinc keeps that `swap` where the inline frame's local-variable scope ends between them.
fun pick(a: String?, b: String?): String? = a ?: b

fun equalsInlineResult(a: String?): Boolean = a == run { "yes" }

fun notEqualsInlineResult(a: String?): Boolean = a != run { "yes" }

fun callWithInlineResult(a: String?): String? = pick(a, run { "yes" })

fun concatInlineResult(a: String): String = a + run { "yes" }

fun callWithInlineLocalResult(a: String, b: String): String = pick(a, run { b })!!

fun box(): String {
    if (!equalsInlineResult("yes")) return "fail equals"
    if (equalsInlineResult(null)) return "fail equals null"
    if (notEqualsInlineResult("yes")) return "fail notEquals"
    if (callWithInlineResult(null) != "yes") return "fail call"
    if (callWithInlineResult("a") != "a") return "fail call kept"
    if (concatInlineResult("a") != "ayes") return "fail concat"
    if (callWithInlineLocalResult("a", "b") != "a") return "fail local"
    return "OK"
}
