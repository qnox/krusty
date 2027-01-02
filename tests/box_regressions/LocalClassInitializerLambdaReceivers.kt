// LANGUAGE: +ContextParameters
// A lambda in a local class's initializer reads a captured receiver (an enclosing instance, an
// extension receiver, a context value) from the constructor parameter, so the class needs no field.

class Outer(val q: Int) {
    inner class Inner {
        fun nested(): Int {
            class L {
                val f = { q }
                val g = { { q } }
            }
            return L().f() + L().g()()
        }
    }
}

class X(var q: Int) {
    fun read(): Int {
        class P {
            val f = { q }
            val w = { q = q + 1 }
        }
        val p = P()
        p.w()
        return p.f()
    }
}

class Scope(val s: String)

fun extension(): String {
    fun Scope.build(): String {
        class E {
            val f = { s }
        }
        return E().f()
    }
    return Scope("e").build()
}

fun receiverLambda(block: Scope.() -> String): String = Scope("r").block()

fun lambda(): String = receiverLambda {
    class R {
        val f: () -> String
        init {
            f = { s }
        }
    }
    R().f()
}

context(scope: Scope)
fun name(): String = scope.s

context(scope: Scope)
fun contextual(): String {
    class C {
        val f = { name() }
    }
    return C().f()
}

fun box(): String {
    if (Outer(4).Inner().nested() != 8) return "nested"
    if (X(1).read() != 2) return "write"
    if (extension() != "e") return "extension"
    if (lambda() != "r") return "lambda"
    if (with(Scope("c")) { contextual() } != "c") return "context"
    return "OK"
}
