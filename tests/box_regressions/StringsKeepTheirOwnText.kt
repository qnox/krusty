// A string owns its text: cutting, joining and copying strings, and letting their sources die,
// leaves every result intact through many collections, whatever the text's length or encoding.
fun makeText(seed: Int, length: Int): String {
    val text = StringBuilder()
    var state = seed
    for (i in 0 until length) {
        state = state * 1103515245 + 12345
        text.append('a' + ((state ushr 16) and 15))
    }
    return text.toString()
}

fun box(): String {
    // A short piece cut from a long string does not depend on the long string staying alive.
    val pieces = ArrayList<String>()
    for (round in 0 until 40) {
        val big = makeText(round, 200_000)
        pieces.add(big.substring(round * 7, round * 7 + 12))
        pieces.add(big.substring(big.length - 5))
    }
    val garbage = ArrayList<String>()
    for (i in 0 until 60_000) garbage.add("garbage " + i + " " + makeText(i, 20))
    garbage.clear()
    for (round in 0 until 40) {
        val big = makeText(round, 200_000)
        if (pieces[round * 2] != big.substring(round * 7, round * 7 + 12)) return "fail piece $round"
        if (pieces[round * 2 + 1] != big.substring(big.length - 5)) return "fail tail $round"
    }

    // Lengths around every allocation size boundary keep their text and length.
    val lengths = ArrayList<String>()
    for (n in 0..70) lengths.add(makeText(n, n))
    for (i in 0 until 30_000) garbage.add(makeText(i, 33))
    for (n in 0..70) {
        if (lengths[n].length != n) return "fail length $n"
        if (lengths[n] != makeText(n, n)) return "fail text $n"
        if (lengths[n].hashCode() != makeText(n, n).hashCode()) return "fail hash $n"
    }

    // Empty, one-character and non-ASCII strings, including a lone zero character in the text.
    val zero = "a\u0000b"
    if (zero.length != 3 || zero[1] != '\u0000' || zero + zero != "a\u0000ba\u0000b") return "fail zero"
    val wide = "ключ😀;"
    val joined = wide + "" + wide.substring(2) + "x".repeat(3)
    if (joined != "ключ😀;" + "юч😀;" + "xxx" || joined.length != 7 + 5 + 3) return "fail wide $joined"
    if (joined.substring(3, 3) != "" || joined.substring(3, 3).length != 0) return "fail empty"

    // A builder's snapshot is unaffected by what the builder does next.
    val builder = StringBuilder("snap")
    val first = builder.toString()
    builder.append("shot")
    val second = builder.toString()
    builder.setLength(2)
    if (first != "snap" || second != "snapshot" || builder.toString() != "sn") return "fail builder"

    // A literal is one object however often it is read, and equal to the same text built at runtime.
    val a = "literal text"
    val b = "literal text"
    if (a !== b) return "fail identity"
    if (a != "literal " + "text".substring(0)) return "fail literal equality"
    return "OK"
}
