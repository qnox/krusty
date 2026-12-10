// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: the element type is a Java method's flexible type variable.

// `java.util.List.of(element)` is a `(Mutable)List<T!>!`. An extension declared on `Collection<E>`
// binds `E` from the receiver's applied supertype, so the result keeps the caller's `T!` and is
// not widened to `Any`.
fun <T> copyOf(element: T) = java.util.List.of(element).toMutableList()

fun <T> appended(element: T) = java.util.Arrays.asList(element).toMutableList().also { it.add(element) }

fun box(): String {
    val copy: MutableList<String> = copyOf("a")
    copy.add("b")
    if (copy.size != 2) return "Fail: copy ${copy.size}"
    val appended: MutableList<String> = appended("x")
    if (appended != listOf("x", "x")) return "Fail: appended $appended"
    return "OK"
}
