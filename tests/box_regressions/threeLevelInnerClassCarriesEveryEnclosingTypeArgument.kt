
class Outer<T>(val t: T) {
    inner class Middle<U>(val u: U) {
        inner class Inner<V>(val v: V) {
            fun result(): String = t.toString() + u.toString() + v.toString()
        }
    }
}

fun box(): String {
    val outer = Outer("O")
    val middle = outer.Middle("K")
    return middle.Inner("").result()
}
