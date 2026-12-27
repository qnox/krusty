// WITH_STDLIB
// A number or a character appended to a builder lands in its text exactly as its own rendering reads,
// across the builder growing, an append of the builder to itself, and the halves of a surrogate pair.
fun box(): String {
    val sb = StringBuilder()
    sb.append(0).append(-1).append(Int.MAX_VALUE).append(Int.MIN_VALUE)
    sb.append(0L).append(-1L).append(Long.MAX_VALUE).append(Long.MIN_VALUE)
    sb.append('a').append('\u0000').append('ж').append('\uFFFF')
    val expected = "0" + "-1" + "2147483647" + "-2147483648" + "0" + "-1" +
        "9223372036854775807" + "-9223372036854775808" + "a" + "\u0000" + "ж" + "\uFFFF"
    if (sb.toString() != expected || sb.length != expected.length) return "fail scalars: $sb"

    val grown = StringBuilder()
    for (i in 0 until 600) {
        grown.append(i).append(',').append(i.toLong() * 100000L).append(';')
    }
    if (grown.length != grown.toString().length) return "fail grown length"
    if (!grown.toString().startsWith("0,0;1,100000;2,200000;")) return "fail grown text"
    if (!grown.toString().endsWith("599,59900000;")) return "fail grown tail"

    val self = StringBuilder("ab")
    self.append(7).append(self).append(8L)
    if (self.toString() != "ab7ab78") return "fail self ${self}"

    val pair = StringBuilder()
    val high = "😀"[0]
    val low = "😀"[1]
    pair.append(high).append(low)
    if (pair.toString() != "😀" || pair.length != 2) return "fail pair ${pair.length}"

    val upper = StringBuilder()
    for (c in "ключ, key 😀") upper.append(c.uppercaseChar())
    if (upper.toString() != "КЛЮЧ, KEY 😀") return "fail upper $upper"
    return "OK"
}
