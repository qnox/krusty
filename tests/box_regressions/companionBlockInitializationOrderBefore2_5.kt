// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: when a class's static state is stored relative to its `companion object` is the
// JVM class initializer's order; Wasm and Native activate a class's statics by their own scheme.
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
