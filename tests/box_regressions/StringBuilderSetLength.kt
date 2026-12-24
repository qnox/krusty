fun box(): String {
    val builder = StringBuilder("hello")
    builder.setLength(3)
    if (builder.toString() != "hel") return "shrink: ${builder}"
    builder.setLength(3)
    if (builder.length != 3) return "same: ${builder.length}"
    builder.setLength(5)
    if (builder.length != 5 || builder[3] != '\u0000' || builder[4] != '\u0000') return "grow"
    builder.setLength(0)
    builder.append("ab")
    builder.setLength(4)
    if (builder.toString() != "ab\u0000\u0000") return "regrown: ${builder.length}"
    builder.setLength(2)
    builder.setLength(4)
    if (builder[2] != '\u0000' || builder[3] != '\u0000') return "stale units survive a shrink and regrow"
    val text = buildString {
        append("x")
        setLength(0)
        append("yz")
    }
    return if (text == "yz") "OK" else "buildString: $text"
}
