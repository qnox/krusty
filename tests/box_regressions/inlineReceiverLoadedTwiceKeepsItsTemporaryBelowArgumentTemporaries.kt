// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: the receiver is a Java call, and the slot layout is the JVM backend's.

// A stdlib inline function that reads its receiver twice (`also`, `apply`) keeps the
// receiver's slot below what the receiver expression allocates when that expression asserts a
// Java value not null: the vararg array of `Arrays.asList` sits one slot higher than the
// receiver, and the lambda's `it` above both.
fun twice(element: String) =
    java.util.Arrays.asList(element).toMutableList().also { it.add(element) }

fun first(e: String) = java.util.Arrays.asList(e, e).first().also { }

fun applied(e: String) = java.util.Arrays.asList(e, e).first().apply { length }

fun box(): String {
    if (twice("x") != listOf("x", "x")) return "FAIL twice"
    if (first("a") != "a") return "FAIL first"
    if (applied("c") != "c") return "FAIL applied"
    return "OK"
}
