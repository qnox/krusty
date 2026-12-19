class Outer<O : Number> {
    inner class Inner<T : O>(val value: T)
}
fun valid(outer: Outer<Int>): Outer<Int>.Inner<Int> = outer.Inner<Int>(1)
fun box(): String = if (valid(Outer<Int>()).value == 1) "OK" else "wrong value"
