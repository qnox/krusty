class Names(private val pkg: String, private val parts: List<String>) {
    fun isGenerated(): Boolean = !(pkg == "kotlin" || pkg.startsWith("kotlin.") || parts.last() == "FlexibleMap")

    fun neitherOf(x: Boolean, y: Boolean): Boolean = !(x || y)

    fun notBoth(x: Boolean, y: Boolean): Boolean = !(x && y)

    fun mixed(x: Boolean, y: Boolean, z: Boolean): Boolean = !((x || y) && z)

    fun doubly(x: Boolean, y: Boolean): Boolean = !!(x || y)
}

fun box(): String {
    val names = Names("kotlin.collections", listOf("List"))
    if (names.isGenerated()) return "kotlin"
    if (!Names("app", listOf("Model")).isGenerated()) return "app"
    if (Names("app", listOf("FlexibleMap")).isGenerated()) return "flexible"
    if (!names.neitherOf(false, false)) return "neither"
    if (names.neitherOf(false, true)) return "either"
    if (names.notBoth(true, true)) return "both"
    if (!names.notBoth(true, false)) return "one"
    if (names.mixed(true, false, true)) return "mixed"
    if (!names.mixed(false, false, true)) return "mixed2"
    if (!names.doubly(false, true)) return "doubly"
    return "OK"
}
