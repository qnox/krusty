// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

interface I {
    companion {
        const val PREFIX = "O"
        const val TEXT = PREFIX + "K"
        internal val tail = "K"
        fun read() = PREFIX + tail
    }
}
class C {
    companion {
        const val PREFIX = "C"
        const val TEXT = PREFIX + "X"
    }
}
annotation class Mark(val text: String)
@Mark(I.TEXT + C.TEXT)
class Annotated
fun box(): String {
    if (I.read() != "OK") return "getter"
    if (I.TEXT + C.TEXT != "OKCX") return "constants"
    return "OK"
}
