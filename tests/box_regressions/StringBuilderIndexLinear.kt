// `StringBuilder` length and indexing cost the units they walk, not the text length: a builder
// grown by appends answers `length` and `get` while it grows, for ASCII and non-ASCII text, and
// stays right after the text is cut, reversed or rejoined.
fun box(): String {
    val ascii = StringBuilder()
    for (i in 0 until 100000) {
        ascii.append('a' + i % 26)
        if (ascii.length != i + 1 || ascii[i] != 'a' + i % 26) return "fail ascii grow $i"
    }
    val wide = StringBuilder()
    val unit = "ключ😀;"
    for (i in 0 until 20000) {
        wide.append(unit)
        if (wide.length != (i + 1) * 7 || wide[wide.length - 1] != ';') return "fail wide grow $i"
    }
    var scanned = 0
    for (i in 0 until wide.length) if (wide[i] == ';') scanned++
    for (i in wide.length - 1 downTo 0) if (wide[i] == ';') scanned++
    if (scanned != 40000) return "fail wide scan $scanned"

    wide.setLength(14)
    if (wide.toString() != unit + unit || wide.length != 14 || wide[13] != ';') return "fail cut"
    wide.append("x")
    if (wide.length != 15 || wide[14] != 'x' || wide[2 + 1] != unit[3]) return "fail append after cut"
    wide.setLength(10)
    if (wide.length != 10 || wide[9] != unit[2]) return "fail cut inside pair"
    wide.reverse()
    if (wide.length != 10 || wide[0] != unit[2]) return "fail reverse"
    wide.append(unit[3])
    if (wide.length != 11) return "fail rejoin ${wide.length}"
    wide.clear()
    if (wide.length != 0) return "fail clear"
    wide.append("é")
    if (wide.length != 1 || wide[0] != 'é') return "fail after clear"
    return "OK"
}
