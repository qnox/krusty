// WITH_STDLIB
// Anonymous objects and local classes that reach a `super` member of their enclosing class capture
// the enclosing instance, and its constructor parameter is ordered by first use like any capture.
open class Base {
    open fun configure(builder: String): String = "base:$builder"
    open fun combine(first: Int, second: String): String = "$first:$second"
}

class Sub : Base() {
    fun fromObject(builder: String, tag: String): String = object {
        fun call(): String = tag + super@Sub.configure(builder)
    }.call()

    fun fromLocal(builder: String, tag: String): String {
        class Local {
            fun call(): String = tag + super@Sub.configure(builder)
        }
        return Local().call()
    }

    inner class Inner {
        fun call(a: Int, b: String): String = super@Sub.combine(a, b)
    }
}

fun box(): String {
    val sub = Sub()
    val a = sub.fromObject("obj", "o:")
    if (a != "o:base:obj") return "object: $a"
    val b = sub.fromLocal("loc", "l:")
    if (b != "l:base:loc") return "local: $b"
    val c = sub.Inner().call(41, "k")
    if (c != "41:k") return "inner: $c"
    return "OK"
}
