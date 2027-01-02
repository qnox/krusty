// The inner classes of a generic local class apply their outer classes' type parameters, and
// those a generic function adds stay out of the JVM signatures.
fun <X> pick(x: X): X {
    class Outer<T>(val t: T) {
        inner class Middle<U>(val u: U) {
            fun self() = this

            fun outer() = this@Outer

            fun captured() = x

            inner class Deep<V>(val v: V) {
                fun self() = this

                fun pair(a: T, b: U) = this
            }
        }

        inner class Plain {
            var other: Plain? = null

            fun self() = this
        }
    }
    val outer = Outer(x)
    val middle = outer.Middle("m")
    val deep = middle.self().Deep(2L).self()
    outer.Plain().self()
    deep.pair(x, "")
    return middle.outer().t
}

fun box(): String {
    class Held<T>(val t: T) {
        inner class Inner<U>(val u: U) {
            fun both() = object {
                val first = t
                val second = u
            }
        }
    }
    val both = Held("O").Inner("K").both()
    return pick(both.first) + both.second
}
