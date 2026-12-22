// A reference to `IntArray::size` reads the length through that same `size` operation.
fun length(values: IntArray): Int {
    val size: (IntArray) -> Int = IntArray::size
    return size(values)
}
fun box(): String = if (length(IntArray(4)) == 4) "OK" else "Fail"
