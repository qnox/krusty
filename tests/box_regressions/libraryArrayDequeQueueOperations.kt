fun box(): String {
    val queue = ArrayDeque<Int>(listOf(2, 4, 6))
    queue.addLast(8)
    queue.addFirst(0)
    val drained = StringBuilder()
    while (queue.isNotEmpty()) {
        drained.append(queue.removeFirst())
    }
    if (drained.toString() != "02468") return "FAIL drained=$drained"
    val wrapped = ArrayDeque<String>()
    for (i in 0 until 20) {
        wrapped.addLast("a$i")
        if (i % 3 == 0) wrapped.removeFirst()
    }
    if (wrapped.size != 13) return "FAIL size=${wrapped.size}"
    if (wrapped.removeLast() != "a19" || wrapped.first() != "a7") return "FAIL ends"
    val booleans = BooleanArray(3).also { it.fill(true, 1, 3) }
    val bytes = ByteArray(3).also { it.fill(7, 1, 3) }
    val chars = CharArray(3).also { it.fill('x', 1, 3) }
    val shorts = ShortArray(3).also { it.fill(7, 1, 3) }
    val ints = IntArray(3).also { it.fill(7, 1, 3) }
    val longs = LongArray(3).also { it.fill(7L, 1, 3) }
    val floats = FloatArray(3).also { it.fill(7f, 1, 3) }
    val doubles = DoubleArray(3).also { it.fill(7.0, 1, 3) }
    val references = arrayOfNulls<String>(3).also { it.fill("r", 1, 3) }
    val filled = "${booleans.toList()}${bytes.toList()}${chars.toList()}${shorts.toList()}" +
        "${ints.toList()}${longs.toList()}${floats.toList()}${doubles.toList()}${references.toList()}"
    val expected = "[false, true, true][0, 7, 7][\u0000, x, x][0, 7, 7][0, 7, 7][0, 7, 7]" +
        "[0.0, 7.0, 7.0][0.0, 7.0, 7.0][null, r, r]"
    if (filled != expected) return "FAIL filled=$filled"
    return "OK"
}
