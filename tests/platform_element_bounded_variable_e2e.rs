//! A type variable with a non-null bound keeps the Java platform mark of what it is bound to.
//! `sorted()` on `listFiles()` is `Array<out T>.sorted(): List<T>` with `T : Comparable<T>` and `T`
//! bound to `File!`, so the elements stay `File!` and a lambda that hands one to a non-null
//! parameter checks it, as kotlinc does.
use super::common;

const SOURCE: &str = r#"import java.io.File

fun <T : Comparable<T>> Array<out T>.ordered(): List<T> = toList()

fun <T> Array<out T>.unordered(): List<T> = toList()

fun nameOf(file: File): String = file.name

fun <T : Any> id(t: T): T = t

class C<T : Any>(val v: T)

fun nullableResult(): String? = id(System.lineSeparator())

fun inferredResult() = id(System.lineSeparator())

val propertyResult = id(System.lineSeparator())

fun constructed() = C(System.lineSeparator())

fun boxedInt() = id(Integer.decode("1"))

fun constructedInt() = C(Integer.decode("1"))

fun orderedNames(dir: File): List<String>? = dir.listFiles()?.ordered()?.map { nameOf(it) }

fun unorderedNames(dir: File): List<String>? = dir.listFiles()?.unordered()?.map { nameOf(it) }

fun box(): String {
    val dir = java.nio.file.Files.createTempDirectory("platform").toFile()
    java.io.File(dir, "b.txt").writeText("")
    java.io.File(dir, "a.txt").writeText("")
    if (nullableResult() == null || inferredResult().isEmpty() || propertyResult.isEmpty()) return "fail argument"
    if (constructed().v.isEmpty() || boxedInt() != 1 || constructedInt().v != 1) return "fail constructed"
    return if (orderedNames(dir) == listOf("a.txt", "b.txt") && unorderedNames(dir)?.sorted() == listOf("a.txt", "b.txt")) "OK" else "fail"
}
"#;

#[test]
fn a_bounded_type_variable_keeps_the_platform_mark_of_its_binding() {
    common::assert_class_code_matches_kotlinc(
        "PlatformElementBoundedVariable",
        SOURCE,
        "PlatformElementBoundedVariableKt",
    );
}
