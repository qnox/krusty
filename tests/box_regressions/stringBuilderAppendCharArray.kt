// WITH_STDLIB
fun box(): String {
    val basic = StringBuilder()
    basic.append(charArrayOf('O', 'K')).append(charArrayOf()).append('!')
    if (basic.toString() != "OK!") return "FAIL basic: $basic"

    val surrogate = StringBuilder("a")
    surrogate.append(charArrayOf('\uD83D', '\uDE00')).append("b")
    if (surrogate.toString() != "a\uD83D\uDE00b") return "FAIL surrogate: $surrogate"

    val split = StringBuilder()
    split.append('\uD83D').append(charArrayOf('\uDE00'))
    if (split.toString() != "\uD83D\uDE00") return "FAIL split: $split"

    val line = StringBuilder()
    line.appendLine(charArrayOf('x', 'y')).append(charArrayOf('z'))
    if (line.toString() != "xy\nz") return "FAIL line: $line"

    return "OK"
}
