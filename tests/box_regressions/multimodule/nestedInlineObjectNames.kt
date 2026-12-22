// MODULE: lib
// FILE: Lib.kt
package lib

interface Collector {
    fun emit(): String
}

inline fun transform(prefix: String): Collector = object : Collector {
    override fun emit(): String = prefix + "t"
}

inline fun mapped(prefix: String): Collector {
    val inner = transform(prefix)
    return object : Collector {
        override fun emit(): String = inner.emit() + "m"
    }
}

inline fun joined(prefix: String): Collector {
    val inner = mapped(prefix)
    return object : Collector {
        override fun emit(): String = inner.emit() + "j"
    }
}

inline fun lambdaTransform(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = block("t")
}

inline fun lambdaMapped(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = lambdaTransform { block(it) + "l" }.emit() + "m"
}

inline fun lambdaJoined(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = lambdaMapped { block(it) + "x" }.emit() + "j"
}
// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun viaMapped(): String = mapped("a").emit()

fun viaJoined(): String = joined("b").emit()

fun viaLambdaMapped(): String = lambdaMapped { "c" + it }.emit()

fun viaLambdaJoined(): String = lambdaJoined { "d" + it }.emit()

fun box(): String {
    if (viaMapped() != "atm") return "FAIL mapped: " + viaMapped()
    if (viaJoined() != "btmj") return "FAIL joined: " + viaJoined()
    if (viaLambdaMapped() != "ctlm") return "FAIL lambda: " + viaLambdaMapped()
    if (viaLambdaJoined() != "dtxlmj") return "FAIL lambda joined: " + viaLambdaJoined()
    return "OK"
}
