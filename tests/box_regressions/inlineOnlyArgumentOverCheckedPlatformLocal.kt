// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java factory returns a platform-typed local, a JVM declaration.
// WITH_STDLIB
fun decode(): String {
    val bytes = java.util.Collections.singletonList(65.toByte())
    return String(bytes.toByteArray(), Charsets.UTF_8)
}

fun box(): String {
    if (decode() != "A") return "Fail decode"
    return "OK"
}
