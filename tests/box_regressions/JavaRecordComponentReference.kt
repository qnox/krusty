// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java record is a JVM class; its component accessor is a Java declaration.
// FILE: R.java
public record R<T>(T value) {}

// FILE: main.kt
fun <T> call(f: () -> T): T = f()
fun <A, B> apply1(a: A, f: (A) -> B): B = f(a)

fun box(): String {
    val generic = R("OK")
    if (call(generic::value) != "OK") return "fail 1"
    if (apply1(generic, R<String>::value) != "OK") return "fail 2"
    return "OK"
}
