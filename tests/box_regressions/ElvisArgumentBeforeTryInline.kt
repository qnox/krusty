// WITH_STDLIB
object Ids {
    fun newId(): String = "new"
}

enum class P { A, B }

private fun idOf(d: String?): String? = d

private inline fun <reified T : Enum<T>> safeEnum(value: String?): T? {
    if (value == null) return null
    return try {
        enumValueOf<T>(value)
    } catch (_: IllegalArgumentException) {
        null
    }
}

class S(val id: String, val org: String, val plan: P)

fun f(d: String?, o: String, p: String?): S = S(
    id = idOf(d) ?: Ids.newId(),
    org = o,
    plan = safeEnum<P>(p) ?: P.A,
)

fun box(): String {
    val a = f("x", "o", "B")
    if (a.id != "x" || a.org != "o" || a.plan != P.B) return "Fail a: ${a.id} ${a.org} ${a.plan}"
    val b = f(null, "o", "zzz")
    if (b.id != "new" || b.plan != P.A) return "Fail b: ${b.id} ${b.plan}"
    val c = f("y", "q", null)
    if (c.id != "y" || c.plan != P.A) return "Fail c: ${c.id} ${c.plan}"
    return "OK"
}
