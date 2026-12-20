// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `System.` reaches a JDK or JVM-only API; other targets have no equivalent.

class Settings {
    val separator = System.getProperty("path.separator")!!
    fun value(): String = separator
}

fun box(): String {
    return if (Settings().value().isNotEmpty()) "OK" else "FAIL"
}
