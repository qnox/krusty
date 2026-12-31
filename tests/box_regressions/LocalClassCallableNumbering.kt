// A local class or an anonymous object numbers its lambdas and local functions once for the whole
// class, in source order, whichever member declares them.
import kotlin.properties.Delegates

fun run2(b: () -> Int): Int = b()

inline fun <T> r(noinline f: () -> T): T = f()

class `a@b`(val p: Int) {
    fun a(): Int = r { p }

    fun b(): Int = r { p + 1 }

    val c: Int = r { p }
}

fun outer(p: Int): Int {
    run2 { p }
    class A {
        fun a(): Int = run2 { p }

        fun b(): Int = run2 { run2 { p } }

        fun c(): Int {
            fun lf(): Int = run2 { p }
            fun lf2(): Int = 1
            return lf() + lf2()
        }

        fun d(): Int {
            fun lf(): Int = 2

            class B {
                val x = { p }
                val y = { p }
            }
            return lf() + B().x() + B().y()
        }

        fun e(): Int {
            var x by Delegates.notNull<Int>()
            val y by lazy { 2 }
            fun sum(): Int = run2 { x + y }
            var z by Delegates.notNull<Int>()
            ;{ p }.toString()
            x = z
            return sum()
        }
    }

    class K(val q: Int = run2 { p }) {
        constructor(text: String) : this(run2 { p + text.length }) {
            run2 { p }
        }

        val g: Int get() = run2 { p }
        var h: Int = run2 { p }
            set(value) {
                field = run2 { value }
            }

        fun k(x: Int = run2 { p }): Int = x

        fun same(): Int = run2 { p }

        fun same(i: Int): Int = run2 { i }
    }

    val o = object {
        val f = { p }
        val g = { p + 1 }

        fun m(): Int = run2 { p }
    }

    run2 { p }
    val a = A()
    val k = K("x")
    k.h = k.g
    return a.a() + a.b() + a.c() + a.d() + a.e() + k.q + k.k() + k.same() + k.same(1) + o.f() + o.g() + o.m()
}

fun box(): String {
    val at = `a@b`(1)
    if (at.a() + at.b() + at.c != 4) return "at"
    val result = outer(1)
    return if (result == 20) "OK" else "fail: $result"
}
