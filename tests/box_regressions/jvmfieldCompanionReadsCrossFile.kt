// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// Cross-file (same module) reads of class- and interface-owner `@JvmField` properties.
// FILE: Decl.kt

package lib
class C {
    companion object {
        @JvmField val Named: String = "x"
    }
}
interface I {
    fun f(): Int
    companion object {
        @JvmField val Default: Int = 42
    }
}
// FILE: Use.kt

package lib
fun box(): String {
    if (C.Named != "x") return "F:class"
    if (I.Default != 42) return "F:iface"
    return "OK"
}
