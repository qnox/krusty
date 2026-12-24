
class Outer<T>(val outer: T) {
    inner class Inner<T>(val inner: T) {
        fun result(): String = this@Outer.outer.toString() + inner.toString()
    }
}

fun box(): String = Outer("O").Inner("K").result()
