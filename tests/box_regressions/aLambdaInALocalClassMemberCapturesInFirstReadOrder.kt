// A lambda in a local class member takes the class's captured values and the instance in the order
// its body first reads them. A local class counts its lifted callables once across all its members,
// in source order.
fun v(s: String, n: Int): String {
    class C(val x: Int) {
        fun a(): () -> String = { "" + x + s + n }
        fun b(): () -> String = { s + x + n }
        fun c(): () -> String = { "" + n + s + x }
        fun d(y: Int): () -> String = { s + y + x }
    }
    val c = C(1)
    return c.a()() + c.b()() + c.c()() + c.d(4)()
}

fun w(s: String, n: Int): String {
    var count = 0
    class C(val x: Int) {
        fun bump(): () -> String = {
            count += x
            "" + s + count + n
        }
    }
    return C(5).bump()()
}

fun numbered(): Int {
    class L {
        val p: () -> Int = { 1 }
        fun a(): Int {
            fun f() = 2
            return f()
        }
        var seen = 0
        init {
            val z = { 3 }
            fun f() = 4
            seen = z() + f()
        }
        val q: () -> Int
            get() = { 5 }
        fun b(x: () -> Int = { 6 }): Int {
            fun f() = 7
            val y = { 8 }
            return f() + x() + y()
        }
        fun b(n: Int): () -> Int = { n }
    }
    val l = L()
    return l.p() + l.a() + l.seen + l.q() + l.b() + l.b(9)()
}

fun box(): String {
    val result = v("a", 2) + w("b", 3) + numbered()
    return if (result == "1a2a122a1a41b5345") "OK" else result
}
