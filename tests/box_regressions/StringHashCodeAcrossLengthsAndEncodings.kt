// WITH_STDLIB
// `String.hashCode()` is the polynomial over UTF-16 units, for texts of every length around a
// block boundary and for ASCII, accented, and supplementary-plane characters in any position.
fun reference(s: String): Int {
    var hash = 0
    for (unit in s) hash = 31 * hash + unit.code
    return hash
}

fun box(): String {
    val pieces = listOf("a", "Z", "~", "\u007f", "é", "ü", "€", "\uD83D\uDE00")
    val texts = ArrayList<String>()
    texts.add("")
    for (length in 1..40) {
        val ascii = StringBuilder()
        for (i in 0 until length) ascii.append('!' + (i * 7 + length) % 90)
        val plain: String = ascii.toString()
        texts.add(plain)
        for (piece in pieces) {
            for (position in listOf(0, length / 2, length - 1)) {
                val mixed = StringBuilder(ascii)
                mixed.insert(position, piece)
                val text: String = mixed.toString()
                texts.add(text)
            }
        }
    }
    for (text in texts) {
        if (text.hashCode() != reference(text)) return "hash of \"$text\": ${text.hashCode()} != ${reference(text)}"
    }
    return "OK"
}
