//! A type variable with a non-null bound keeps the Java platform mark of what it is bound to.
//! `sorted()` on `listFiles()` is `Array<out T>.sorted(): List<T>` with `T : Comparable<T>` and `T`
//! bound to `File!`, so the elements stay `File!` and a lambda that hands one to a non-null
//! parameter checks it, as kotlinc does.
use super::common;

const SOURCE: &str = r#"import java.io.File

fun <T : Comparable<T>> Array<out T>.ordered(): List<T> = toList()

fun <T> Array<out T>.unordered(): List<T> = toList()

fun nameOf(file: File): String = file.name

fun orderedNames(dir: File): List<String>? = dir.listFiles()?.ordered()?.map { nameOf(it) }

fun unorderedNames(dir: File): List<String>? = dir.listFiles()?.unordered()?.map { nameOf(it) }

fun box(): String {
    val dir = java.nio.file.Files.createTempDirectory("platform").toFile()
    java.io.File(dir, "b.txt").writeText("")
    java.io.File(dir, "a.txt").writeText("")
    return if (orderedNames(dir) == listOf("a.txt", "b.txt") && unorderedNames(dir)?.sorted() == listOf("a.txt", "b.txt")) "OK" else "fail"
}
"#;

#[test]
fn a_bounded_type_variable_keeps_the_platform_mark_of_its_binding() {
    common::assert_class_code_matches_kotlinc("PlatformElementBoundedVariable", SOURCE, "PlatformElementBoundedVariableKt");
}
