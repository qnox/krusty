// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// A Java type parameter bound to a primitive stays the flexible platform type, so an element
// that Java code left null is read without a check.

fun box(): String {
    val v = java.util.Vector<Int>()
    v.setSize(1)
    val s = java.util.Stack<Long>()
    s.setSize(1)
    val first = v[0]
    val second = s.get(0)
    return if (first == null && second == null) "OK" else "fail"
}
