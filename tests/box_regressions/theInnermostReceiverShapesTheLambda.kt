// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.` reaches a JDK or JVM-only API; other targets have no equivalent.
// FILE: Main.kt
package repro
class Outer {
    fun Outer.forEach(block: (Int) -> Unit) { block(7) }
    fun go(list: java.util.ArrayList<String>): Int {
        var n = 0
        with(list) { forEach { n += it.length } }
        return n
    }
}
fun box(): String {
    val list = java.util.ArrayList<String>()
    list.add("abc")
    list.add("de")
    val n = Outer().go(list)
    return if (n == 5) "OK" else "fail: " + n
}
