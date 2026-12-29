fun box(): String {
    if ("a-b-c".replace('-', '_') != "a_b_c") return "ascii: ${"a-b-c".replace('-', '_')}"
    if ("none".replace('x', 'y') != "none") return "absent"
    if ("".replace('x', 'y') != "") return "empty"
    if ("héllo wörld".replace('ö', 'o') != "héllo world") return "two-byte"
    if ("héllo".replace('l', '\u20AC') != "hé\u20AC\u20ACo") return "wider"
    if ("AbC".replace('b', 'X', ignoreCase = true) != "AXC") return "ignoring case"
    if ("ABC".replace('b', 'X') != "ABC") return "case kept"
    // A replacement works on UTF-16 units, so a surrogate half goes and the pair around it is cut.
    val cut = "a\uD83D\uDE00b".replace('\uD83D', 'x')
    if (cut.length != 4 || cut[1] != 'x' || cut[2] != '\uDE00') return "pair: ${cut.length}"
    return "OK"
}
