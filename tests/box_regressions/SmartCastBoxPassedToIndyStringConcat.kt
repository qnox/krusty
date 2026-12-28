// A template operand that a null check smart-casts from a nullable box to its primitive reaches
// the string concatenation as the box the variable holds, not unboxed first.
fun render(exitCode: Int?, memory: Long?, flag: Boolean?, grade: Char?, ratio: Double?): String {
    val parts = StringBuilder()
    if (exitCode != null) parts.append(" (exit_code=$exitCode)")
    if (memory != null) parts.append(" --memory=$memory")
    if (flag != null) parts.append(" flag=$flag")
    if (grade != null) parts.append(" grade=$grade")
    if (ratio != null) parts.append(" ratio=$ratio")
    return parts.toString()
}

fun box(): String {
    val text = render(3, 5L, true, 'a', 1.5)
    if (text != " (exit_code=3) --memory=5 flag=true grade=a ratio=1.5") return "Fail: $text"
    val none = render(null, null, null, null, null)
    return if (none == "") "OK" else "Fail: $none"
}
