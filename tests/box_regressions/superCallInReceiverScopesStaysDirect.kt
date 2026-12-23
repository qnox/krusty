// WITH_STDLIB
// A `super` call inside `with`, a member extension, a lambda or a receiver lambda of the class that
// owns it is a direct call of the lifted method; only a call from a nested class goes through an
// enclosing accessor, which follows the lifted lambdas in the class file.
open class Base {
    open fun configure(builder: String): String = "base:$builder"
    open fun combine(first: Int, second: String): String = "$first:$second"
}

class Sub : Base() {
    override fun configure(builder: String): String = with(builder) {
        super.configure(this)
    }

    inner class Inner {
        fun call(a: Int, b: String): String = super@Sub.combine(a, b)
    }

    fun fromLambda(builder: String): () -> String = { super.configure(builder) }

    fun String.ext(): String = super.configure(this)

    fun fromRecvLambda(): String.() -> String = { super.configure(this) }
}

fun box(): String {
    val sub = Sub()
    val a = sub.configure("cfg")
    if (a != "base:cfg") return "configure: $a"
    val c = sub.Inner().call(41, "k")
    if (c != "41:k") return "inner: $c"
    val d = sub.fromLambda("lam")()
    if (d != "base:lam") return "lambda: $d"
    val e = with(sub) { "ext".ext() }
    if (e != "base:ext") return "ext: $e"
    val f = "recv".(sub.fromRecvLambda())()
    if (f != "base:recv") return "recvLambda: $f"
    return "OK"
}
