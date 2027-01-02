// A function value converted to a fun interface in a local class adds a lifted method. The members
// written after it keep their places in the class's one numbering.
fun interface F { fun f(): String }
fun use(f: F): String = f.f()
fun top(): String {
    class L {
        fun z(): String {
            val g = { "z" }
            return use(g)
        }
        fun a(): String {
            val h = { "a" }
            return h()
        }
        fun a(n: Int): String {
            val h = { "n" }
            return use(h) + { "m" }()
        }
        val p: () -> String = { "p" }
        fun c(): String {
            val h: () -> String = { "c" }
            return use(h) + { "d" }()
        }
    }
    val l = L()
    return l.z() + l.a() + l.a(1) + l.p() + l.c()
}
fun box(): String = top().let { if (it == "zanmpcd") "OK" else it }
