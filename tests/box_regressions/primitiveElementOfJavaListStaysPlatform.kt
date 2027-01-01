// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// A Java type parameter bound to a primitive stays the flexible platform type, so an element
// that Java code left null is read without a check.

fun prefixed(v: java.util.Vector<Int>) = "" + v[0].toString()

fun templated(v: java.util.Vector<Char>) = "${v[0].toString()}!"

fun hashed(v: java.util.Vector<Int>) = v[0].hashCode()

fun shown(v: java.util.Vector<Int>) = v[0].toString()

fun converted(v: java.util.Vector<Double>) = v[0].toInt()

// `Hashtable.get` overrides `Map.get`, so it returns a nullable type, not the platform one.
fun missing(v: java.util.Hashtable<String, Int>) = "a" + v["a"].toString()

fun failsOnNull(read: () -> Any): Boolean =
    try {
        read()
        false
    } catch (e: NullPointerException) {
        true
    }

fun box(): String {
    val v = java.util.Vector<Int>()
    v.setSize(1)
    val s = java.util.Stack<Long>()
    s.setSize(1)
    val first = v[0]
    val second = s.get(0)
    val chars = java.util.Vector<Char>()
    chars.setSize(1)
    if (!failsOnNull { prefixed(v) } || !failsOnNull { templated(chars) }) return "appended null"
    if (!failsOnNull { hashed(v) } || shown(v) != "null") return "member"
    val doubles = java.util.Vector<Double>()
    doubles.add(Double.NaN)
    if (converted(doubles) != 0) return "converted"
    if (missing(java.util.Hashtable<String, Int>()) != "anull") return "missing"
    return if (first == null && second == null) "OK" else "fail"
}
