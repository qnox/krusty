// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `Class<` reaches a JDK or JVM-only API; other targets have no equivalent.

fun load(name: String): Class<*>? = if (name.isEmpty()) null else Class.forName(name)

fun pairs(names: List<String>) =
    names.mapNotNull { name -> load(name)?.kotlin }
        .mapNotNull { type -> type to type.simpleName }

fun box(): String {
    val result = pairs(listOf("java.lang.String", "")).single()
    return if (result.first == String::class && result.second == "String") "OK" else "FAIL"
}
