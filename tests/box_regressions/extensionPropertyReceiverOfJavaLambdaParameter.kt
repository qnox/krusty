// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java functional interface's parameter is platform-typed, a JVM declaration.
// WITH_STDLIB
import java.io.File
import java.io.FileFilter

val File.suffix: String get() = name.substringAfterLast('.', "")

fun matching(files: Array<File>): List<String> {
    val filter = FileFilter { file -> file.suffix == "yml" || file.suffix == "yaml" }
    return files.filter { filter.accept(it) }.map { it.name }
}

fun box(): String {
    val files = arrayOf(File("a.yml"), File("b.txt"), File("c.yaml"))
    if (matching(files) != listOf("a.yml", "c.yaml")) return "Fail matching"
    return "OK"
}
