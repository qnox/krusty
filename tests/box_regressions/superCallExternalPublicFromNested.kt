// WITH_STDLIB
// MODULE: lib
// FILE: Base.kt
package dep

open class Base {
    open fun configure(builder: String): String = "base:$builder"
    open fun combine(first: Int, second: String): String = "$first:$second"
    protected open fun hidden(value: Int): Int = value + 1
}

// MODULE: main(lib)
// FILE: Sub.kt
import dep.Base

class Sub : Base() {
    override fun configure(builder: String): String = with(builder) {
        super.configure(this)
    }

    fun fromObject(builder: String): String = object {
        fun call(): String = super@Sub.configure(builder)
    }.call()

    inner class Inner {
        fun call(a: Int, b: String): String = super@Sub.combine(a, b) + ":" + super@Sub.hidden(a)
    }

    fun fromLambda(builder: String): () -> String = { super.configure(builder) }

    fun String.ext(): String = super.configure(this)

    fun fromRecvLambda(): String.() -> String = { super.configure(this) }

    fun fromLocal(builder: String): String {
        class Local {
            fun call(): String = super@Sub.configure(builder)
        }
        return Local().call()
    }
}

fun box(): String {
    val sub = Sub()
    val a = sub.configure("cfg")
    if (a != "base:cfg") return "configure: $a"
    val b = sub.fromObject("obj")
    if (b != "base:obj") return "object: $b"
    val c = sub.Inner().call(41, "k")
    if (c != "41:k:42") return "inner: $c"
    val d = sub.fromLambda("lam")()
    if (d != "base:lam") return "lambda: $d"
    val e = with(sub) { "ext".ext() }
    if (e != "base:ext") return "ext: $e"
    val f = "recv".(sub.fromRecvLambda())()
    if (f != "base:recv") return "recvLambda: $f"
    val g = sub.fromLocal("loc")
    if (g != "base:loc") return "local: $g"
    return "OK"
}
