// Index-taking string operations (`split`, `indexOf` from a start, `substring`) cost the text they
// cover, not the position they start at: a long text splits into many parts in linear time, for
// ASCII text and for text with multi-byte and surrogate-pair characters alike.
fun box(): String {
    val ascii = StringBuilder()
    for (i in 0 until 40000) ascii.append("key=1;")
    val parts = ascii.toString().split(';')
    if (parts.size != 40001) return "fail ascii split: ${parts.size}"
    if (parts[39999] != "key=1" || parts[40000] != "") return "fail ascii parts"

    val wide = StringBuilder()
    for (i in 0 until 40000) wide.append("ключ=\uD83D\uDE00;")
    val wideParts = wide.toString().split(';')
    if (wideParts.size != 40001) return "fail wide split: ${wideParts.size}"
    if (wideParts[39999] != "ключ=\uD83D\uDE00" || wideParts[0].length != 7) return "fail wide parts"

    val text = "aб😀cб😀d"
    if (text.indexOf("б", 2) != 5) return "fail indexOf string: ${text.indexOf("б", 2)}"
    if (text.indexOf('c', 1) != 4) return "fail indexOf char"
    if (text.indexOf('d', 3) != 8) return "fail indexOf char d: ${text.indexOf('d', 3)}"
    if (text.indexOf(text[3], 0) != 3) return "fail low surrogate: ${text.indexOf(text[3], 0)}"
    if (text.lastIndexOf('б') != 5) return "fail lastIndexOf"
    if (text.substring(3, 6) != text[3] + "cб") return "fail substring split pair"
    if (text.substring(5) != "б😀d") return "fail substring tail"
    if ("hello".indexOf("lo", 1) != 3 || "hello".indexOf('z') != -1 || "hello".lastIndexOf('l') != 3) {
        return "fail ascii search"
    }
    return "OK"
}
