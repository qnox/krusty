// KOTLINC_VERSION: [2.4.0,2.5.0)
// LANGUAGE: +CompanionBlocksAndExtensions
// Before 2.5 the JVM and kotlinc-native store every block property of a class before its
// `companion object` initializes; kotlinc-wasm already initializes in program order.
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
    val programOrder = BACKEND_UNDER_TEST.startsWith("WASM")
    val expected = if (programOrder) "b1o1oio2b2|ob" else "b1b2o1oio2|bo"
    return if (log == expected) "OK" else log
}
