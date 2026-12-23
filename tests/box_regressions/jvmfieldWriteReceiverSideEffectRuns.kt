// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// `side().Counter = 7`: kotlinc EVALUATES the write receiver (then `pop; putstatic`) while a READ
// receiver of the same shape is dropped entirely (measured: `sideW().Counter = 7; sideR().Counter`
// prints only "w" — the direct `getstatic` has no call). The write lowering must keep the
// receiver's effects in order; the read keeps dropping them.
// FILE: WriteRecv.kt

class C {
    companion object {
        @JvmField var Counter: Int = 0
    }
}
var log: String = ""
fun sideW(): C.Companion { log += "w"; return C.Companion }
fun sideR(): C.Companion { log += "r"; return C.Companion }
fun box(): String {
    sideW().Counter = 7
    if (log != "w") return "F:w-not-evaluated:" + log
    if (C.Counter != 7) return "F:store"
    val read = sideR().Counter
    if (read != 7) return "F:read"
    if (log != "w") return "F:r-evaluated:" + log
    return "OK"
}
