// A local class declared in an inner class's member reaches the outer class's property through the
// enclosing instances: the property is no value of its own to capture.

class Outer(val q: Int) {
    val r = 1

    inner class Inner {
        fun inMethod(): Int {
            class L {
                fun f() = q + r
            }
            return L().f()
        }

        fun inInitializer(): Int {
            class L {
                val f = q + r
            }
            return L().f
        }

        fun inLambda(): Int {
            class L {
                fun f() = { { q } }
            }
            return L().f()()()
        }
    }
}

fun box(): String {
    val inner = Outer(4).Inner()
    return if (inner.inMethod() == 5 && inner.inInitializer() == 5 && inner.inLambda() == 4) {
        "OK"
    } else {
        "fail: ${inner.inMethod()} ${inner.inInitializer()} ${inner.inLambda()}"
    }
}
