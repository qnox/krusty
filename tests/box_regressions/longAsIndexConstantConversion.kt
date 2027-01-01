// `get` and `set` operators that take a `Long` index, called with indices written as constant
// conversions; a compound assignment reads and writes through the same index.
operator fun IntArray.get(position: Long): Int = this[position.toInt()]

operator fun IntArray.set(position: Long, value: Int) {
    this[position.toInt()] = value
}

fun box(): String {
    val counts = IntArray(3)
    counts[1.toLong()] = 5
    counts[1.toLong()] += 4
    counts[2.toLong()] -= 1
    counts[0.toLong()] = counts[1.toLong()] * 2
    if (counts[0] != 18 || counts[1] != 9 || counts[2] != -1) {
        return "Fail: ${counts[0]}, ${counts[1]}, ${counts[2]}"
    }
    return "OK"
}
