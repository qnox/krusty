// A member extension whose receiver has the same type as an enclosing instance. Inside a local
// class or object, `this@Name` is the enclosing instance and the bare name is the receiver's
// member, so both values are captured and each read takes its own.
class Outer(val q: Int) {
    inner class Inner(val z: Int) {
        fun Outer.inClass(): Int {
            class L { fun f() = q * 1000 + z * 100 + this@Outer.q }
            return L().f()
        }

        fun Outer.inObject(): Int {
            val o = object { fun f() = q * 1000 + this@Outer.q }
            return o.f()
        }

        fun Outer.enclosingFirst(): Int {
            class L { fun f() = this@Outer.q * 1000 + q }
            return L().f()
        }

        fun Outer.inInitializers(): Int {
            val o = object {
                val own = q
                val enclosing = this@Outer.q
            }
            return o.own * 1000 + o.enclosing
        }

        fun Outer.inNested(): Int {
            class L {
                inner class M { fun f() = q * 1000 + this@Outer.q }
                fun f() = M().f()
            }
            return L().f()
        }

        fun run(): List<Int> {
            val other = Outer(5)
            return listOf(
                other.inClass(),
                other.inObject(),
                other.enclosingFirst(),
                other.inInitializers(),
                other.inNested(),
            )
        }
    }

    fun Outer.own(): Int {
        class L { fun f() = q * 1000 + this@Outer.q }
        val o = object { fun f() = q * 1000 + this@Outer.q }
        return L().f() * 10000 + o.f()
    }

    fun runOwn() = Outer(7).own()
}

fun box(): String {
    val values = Outer(4).Inner(2).run()
    if (values != listOf(5204, 5004, 4005, 5004, 5004)) return "inner: $values"
    val own = Outer(3).runOwn()
    if (own != 70037003) return "own: $own"
    return "OK"
}
