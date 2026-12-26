// WITH_STDLIB
object Ids {
    fun newId(): String = "new"
}

class S(val id: String, val org: String, val plan: String)

private fun idOf(d: String?): String? = d

private inline fun <reified T> castOrNull(value: Any?): T? {
    if (value == null) return null
    return try {
        value as T
    } catch (_: ClassCastException) {
        null
    }
}

fun f(d: String?, o: String, p: Any?): S = S(
    id = idOf(d) ?: Ids.newId(),
    org = o,
    plan = castOrNull<String>(p) ?: "A",
)

fun box(): String {
    val a = f("x", "o", "B")
    if (a.id != "x" || a.org != "o" || a.plan != "B") return "Fail a: ${a.id} ${a.org} ${a.plan}"
    val b = f(null, "o", 42)
    if (b.id != "new" || b.plan != "A") return "Fail b: ${b.id} ${b.plan}"
    val c = f("y", "q", null)
    if (c.id != "y" || c.plan != "A") return "Fail c: ${c.id} ${c.plan}"
    return "OK"
}
