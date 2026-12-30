// A local class or object that captures several enclosing instances separately, as a member
// extension of an inner class makes it, numbers their fields `this$0`, `this$1`, `this$2` in the
// order its constructor takes them.
class Outer(val a: Int) {
    inner class Middle(val b: Int) {
        inner class Inner(val c: Int) {
            fun Outer.sum(): Int {
                class OuterFirst { fun f() = this@Outer.a + this@Middle.b * 10 + c * 100 }
                class InnerFirst { fun f() = c + this@Middle.b * 10 + this@Outer.a * 100 }
                class Skipping { fun f() = c + this@Outer.a * 10 }
                class OuterOnly { fun f() = this@Outer.a }
                val anonymous = object { fun f() = this@Outer.a + c * 10 }
                return OuterFirst().f() + InnerFirst().f() * 1000 +
                    (Skipping().f() + OuterOnly().f() + anonymous.f()) * 1000000
            }

            fun run() = Outer(4).sum()
        }
    }
}

fun box(): String {
    val result = Outer(1).Middle(2).Inner(3).run()
    return if (result == 45123321) "OK" else "$result"
}
