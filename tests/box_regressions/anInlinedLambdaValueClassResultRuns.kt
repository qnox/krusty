OPTIONAL_JVM_INLINE_ANNOTATION value class Id(val value: String)

class Registry {
    private val ids = mapOf("a" to "x")
    fun find(slug: String): Id? = ids[slug]?.let { Id(it) }
}

fun viaLet(s: String): Id = s.let { Id(it) }
fun viaSafeLet(s: String?): Id? = s?.let { Id(it) }
fun viaRun(s: String): Id = s.run { Id(this) }
fun viaWith(s: String): Id = with(s) { Id(this) }
fun mapped(xs: List<String>): List<Id> = xs.map { Id(it) }
fun alsoId(s: String): Id = Id(s).also { it.value.length }
fun stored(s: String?): Id? {
    val id = s?.let { Id(it) }
    return id
}

fun box(): String {
    if (Registry().find("a") != Id("x")) return "find"
    if (Registry().find("b") != null) return "find missing"
    if (viaLet("l").value != "l") return "let"
    if (viaSafeLet("s") != Id("s") || viaSafeLet(null) != null) return "safe let"
    if (viaRun("r").value != "r") return "run"
    if (viaWith("w").value != "w") return "with"
    if (stored("v") != Id("v")) return "stored"
    if (mapped(listOf("x", "y")) != listOf(Id("x"), Id("y"))) return "map"
    if (alsoId("a") != Id("a")) return "also"
    return "OK"
}
