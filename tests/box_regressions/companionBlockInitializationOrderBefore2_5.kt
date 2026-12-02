// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: before 2.5 the JVM and kotlinc-native store every block property with the
// companion object; kotlinc-wasm already initializes in program order (see
// companionBlockInitializationOrderWasmBefore2_5.kt).
// KOTLINC_VERSION: [2.4.0,2.5.0)
// LANGUAGE: +CompanionBlocksAndExtensions
// Before 2.5 every block property of a class is stored before its `companion object` initializes.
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
    return if (log == "b1b2o1oio2|bo") "OK" else log
}
