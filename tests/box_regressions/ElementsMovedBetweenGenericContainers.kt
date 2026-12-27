// WITH_STDLIB
// An element read out of a generic container as its primitive type and stored again keeps its
// value: through arrays and lists, past a write to the source, around arithmetic that changes it,
// and across the widening and narrowing that make it another scalar.
fun <T> move(from: Array<T>, to: Array<T>, count: Int) {
    for (i in 0 until count) to[i] = from[i]
}

fun box(): String {
    val ints = arrayOf(1, 200, -3, Int.MAX_VALUE, Int.MIN_VALUE)
    val copy = arrayOfNulls<Int>(ints.size) as Array<Int>
    for (i in ints.indices) copy[i] = ints[i]
    if (copy.toList() != ints.toList()) return "int array: ${copy.toList()}"

    val longs = mutableListOf(1L, Long.MAX_VALUE, -7L)
    val longCopy = MutableList(longs.size) { 0L }
    for (i in longs.indices) longCopy[i] = longs[i]
    if (longCopy != longs) return "long list: $longCopy"

    val doubles = arrayOf(0.0, -0.0, Double.NaN, 1.5, Double.POSITIVE_INFINITY)
    val doubleCopy = arrayOfNulls<Double>(doubles.size) as Array<Double>
    for (i in doubles.indices) doubleCopy[i] = doubles[i]
    for (i in doubles.indices) if (doubles[i].toBits() != doubleCopy[i].toBits()) return "double bits at $i"

    // The source changes after the read: the copy holds what was read.
    val source = arrayOf(10, 20)
    val held = source[0]
    source[0] = 99
    val target = arrayOf(0, 0)
    target[0] = held
    if (target[0] != 10 || source[0] != 99) return "write after read: ${target[0]} ${source[0]}"

    // A changed value is a new value.
    val changed = arrayOf(0, 0)
    for (i in 0..1) changed[i] = source[i] + 1
    if (changed.toList() != listOf(100, 21)) return "arithmetic: ${changed.toList()}"

    // Another scalar type: the stored element is the converted value.
    val bytes = arrayOf<Byte>(5, -6)
    val shorts = arrayOfNulls<Short>(2) as Array<Short>
    for (i in 0..1) shorts[i] = bytes[i].toShort()
    if (shorts.toList() != listOf<Short>(5, -6)) return "widened: ${shorts.toList()}"
    val chars = arrayOf('a', 'z')
    val codes = arrayOfNulls<Int>(2) as Array<Int>
    for (i in 0..1) codes[i] = chars[i].code
    if (codes.toList() != listOf(97, 122)) return "char codes: ${codes.toList()}"

    val generic = arrayOf("a", "b")
    val genericCopy = arrayOfNulls<String>(2) as Array<String>
    move(generic, genericCopy, 2)
    if (genericCopy.toList() != listOf("a", "b")) return "generic"

    return "OK"
}
