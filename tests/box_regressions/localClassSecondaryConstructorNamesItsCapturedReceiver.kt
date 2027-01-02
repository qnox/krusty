// A local class's secondary constructor receives the captured enclosing instance, which kotlinc
// names `$receiver` in its local-variable table, as in the primary constructor.
class H {
    val h = "O"

    fun delegating(): String {
        class L(val x: String) {
            constructor() : this(h)
        }
        return L().x
    }

    fun only(): String {
        class M {
            val x: String

            constructor(s: String) {
                x = h + s
            }
        }
        return M("").x
    }

    fun withValue(p: String): String {
        class N(val x: String) {
            constructor() : this(h + p)
        }
        return N().x
    }
}

fun box(): String {
    val host = H()
    val result = host.delegating() + host.only() + host.withValue("K")
    return if (result == "OOOK") "OK" else result
}
