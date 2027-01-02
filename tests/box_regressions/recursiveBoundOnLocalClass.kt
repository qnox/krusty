// A body-local class whose type parameter's bound names the parameter itself.

fun own(): Int {
    class Ordered<V : Comparable<V>>(val value: V) {
        fun max(other: V): V = if (value < other) other else value
    }
    return Ordered(1).max(2) + Ordered(3).value
}

fun nested(k: String): String {
    class Outer<T>(val t: T) {
        inner class Middle<U>(val u: U) {
            inner class Inner<V : Comparable<V>>(val v: V) {
                fun captured(): String = k
            }

            fun make() = Inner(u.toString())
        }
    }
    return Outer(1).Middle("m").make().captured()
}

fun anonymous(): String {
    val holder = object {
        inner class Box<V : Comparable<V>>(var item: V)

        fun make() = Box("O")
    }
    return holder.make().item
}

fun box(): String = if (own() == 5) anonymous() + nested("K") else "fail"
