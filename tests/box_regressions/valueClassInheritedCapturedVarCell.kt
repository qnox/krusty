// A local class that extends a local class capturing a `var` passes the holder on to its superclass
// constructor, from a primary constructor and from a secondary one.

OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val n: Int)

fun box(): String {
    var o: I = I(1)
    open class Base {
        open fun current(): Any = o
    }
    class Sub : Base() {
        override fun current(): Any {
            o = I(7)
            return super.current()
        }
    }
    val inherited = "${Sub().current()}"
    class Later : Base {
        constructor(n: Int) : super() {
            o = I(n)
        }
    }
    val secondary = "${Later(9).current()}"
    var count = 1
    open class Counting {
        fun read(): Int = count
    }
    class Raising : Counting() {
        fun raise() {
            count += 1
        }
    }
    val raising = Raising()
    raising.raise()
    val got = "$inherited;$secondary;${raising.read()} $count"
    return if (got == "I(n=7);I(n=9);2 2") "OK" else got
}
