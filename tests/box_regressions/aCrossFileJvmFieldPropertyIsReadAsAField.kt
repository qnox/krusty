// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// The same reads across a FILE boundary, where the consumer sees the declaration through the
// module's symbols rather than its own IR.
// FILE: Lib.kt
package lib

class Holder(@JvmField val p: String) {
    @JvmField var q: Int = 1
}
// FILE: Use.kt
import lib.Holder

fun box(): String {
    val h = Holder("a")
    h.q = 7
    return if (h.p == "a" && h.q == 7) "OK" else "fail"
}
