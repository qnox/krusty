// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.nio` reaches a JDK or JVM-only API; other targets have no equivalent.

fun box(): String {
    val path = java.nio.file.Path.of("dir", "file")
    if (!path.toString().endsWith("file")) return "path " + path.toString()
    if (path.fileName.toString() != "file") return "fileName"
    val built = StringBuilder("OK").toString()
    return if (built == "OK") "OK" else built
}
