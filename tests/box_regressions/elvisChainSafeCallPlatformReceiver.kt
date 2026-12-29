// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java getter returns a platform-typed value, a JVM declaration.
// WITH_STDLIB
fun platform(a: String?, properties: java.util.Properties?): String =
    a?.trim() ?: properties?.getProperty("missing") ?: "fallback"

fun box(): String {
    if (platform(null, java.util.Properties()) != "fallback" || platform(" a ", null) != "a") return "Fail platform"
    return "OK"
}
