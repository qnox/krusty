// KOTLINC_VERSION: [2.4.20,2.5.0)
// JVM_PLATFORM_BEHAVIOR: NativeClassInitializesAlone, WasmClassInitializesInItsConstructor
// LANGUAGE: +CompanionBlocks
// FILE: Main.kt
fun box(): String {
    // The log's own file is initialized before any class touches it, so the order below is the
    // classes' alone.
    log += ""
    // Before 2.5 a class initializes its companion object after every block property, whatever
    // order they were written in. The first use of each class is a read of a block property
    // declared in another file.
    Derived.d
    log += "|"
    A.b2
    log += "|"
    B.b
    // kotlinc-wasm already initializes in program order.
    val expected = if (BACKEND_UNDER_TEST.startsWith("WASM")) "bwd|b1o1oio2b2|ob" else "bwd|b1b2o1oio2|bo"
    return if (log == expected) "OK" else log
}

// FILE: Classes.kt
var log = ""

fun l(step: String): String {
    log += step
    return step
}

open class Base {
    companion { val b = l("b") }
    companion object { init { l("w") } }
}

class Derived : Base() {
    companion { val d = l("d") }
}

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
