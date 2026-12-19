// Lookups at scattered positions of a long non-ASCII string cost a bounded walk each, not the
// distance from the start, the end or the previous lookup.
fun box(): String {
    val unit = "ключ😀;"
    val text = StringBuilder()
    for (i in 0 until 60000) text.append(unit)
    val big = text.toString()
    if (big.length != 60000 * 7) return "fail length ${big.length}"
    var seed = 12345L
    var checked = 0
    for (round in 0 until 40000) {
        seed = (seed * 1103515245L + 12345L) and 0x7fffffffL
        val at = (seed % (big.length - 8).toLong()).toInt()
        if (big[at] != unit[at % 7]) return "fail charAt $at"
        val start = at - at % 7
        if (big.substring(start, start + 7) != unit) return "fail substring $start"
        if (big.indexOf(';', at) != start + 6) return "fail indexOf $at"
        if (big.regionMatches(start, unit, 0, 7).not()) return "fail regionMatches $start"
        checked++
    }
    if (big.substring(big.length / 2 + 3, big.length / 2 + 4).length != 1) return "fail middle"
    return if (checked == 40000) "OK" else "fail count $checked"
}
