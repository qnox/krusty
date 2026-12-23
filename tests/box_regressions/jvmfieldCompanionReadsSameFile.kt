// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// Same-file reads (and a write through the companion `var`) resolve against the hoisted public
// field — `getstatic`/`putstatic C.Name` directly, since no accessor exists to call.
// FILE: SameFile.kt

class C {
    companion object {
        @JvmField val Named: String = "x"
        @JvmField var Counter: Int = 7
    }
}
fun box(): String {
    if (C.Named != "x") return "F:val"
    C.Counter = C.Counter + 1
    if (C.Counter != 8) return "F:var"
    return "OK"
}
