// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: Java declares the fixed-arity overload next to its vararg twin, as `List.of`
// does; a Java parameter is a platform type.

// A Java parameter reads as the platform `E!`, the vararg's element as the plain `E`. The two are
// equally specific for one argument, so the declaration without a vararg wins, as in kotlinc: the
// call must not allocate an array for the vararg overload.
// FILE: Twins.java
public interface Twins {
    static <E> String of(E e) { return "fixed"; }
    @SafeVarargs
    static <E> String of(E... es) { return "vararg"; }
    static String text(String s) { return "fixed"; }
    static String text(String... s) { return "vararg"; }
}

// FILE: test.kt
fun <T> generic(e: T) = Twins.of(e)

fun box(): String {
    if (Twins.of("a") != "fixed") return "Fail: element ${Twins.of("a")}"
    if (generic(1) != "fixed") return "Fail: generic ${generic(1)}"
    if (Twins.text("a") != "fixed") return "Fail: text ${Twins.text("a")}"
    if (Twins.of("a", "b") != "vararg") return "Fail: two ${Twins.of("a", "b")}"
    return "OK"
}
