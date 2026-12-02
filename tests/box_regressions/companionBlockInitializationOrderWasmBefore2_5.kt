// TARGET_BACKEND: WASM_JS, WASM_WASI
// PLATFORM-SPECIFIC: the JVM and kotlinc-native keep the earlier order before 2.5 (see
// companionBlockInitializationOrderBefore2_5.kt); kotlinc-wasm has program order throughout.
// KOTLINC_VERSION: [2.4.0,2.5.0)
// LANGUAGE: +CompanionBlocksAndExtensions
// kotlinc-wasm initializes a class's static state in program order in every release.
var log = ""
fun l(s: String): String { log += s; return s }
class A {
    companion { val b1 = l("b1") }
    companion object {
        val o1 = l("o1")
        init { l("oi") }
        val o2 = l("o2")
    }
    companion { val b2 = l("b2") }
}
class B {
    companion object { val o = l("o") }
    companion { val b = l("b") }
}
fun box(): String {
    A.b1
    log += "|"
    B.b
    return if (log == "b1o1oio2b2|ob") "OK" else log
}
