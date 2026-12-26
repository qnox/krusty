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
        // A string keeps its hash once computed: asking again, and after the length and an index
        // have been asked for, answers the same.
        if (text.hashCode() != reference(text)) return "second hash of \"$text\""
        if (text.length > 0 && text[text.length - 1] == '\u0000') return "unexpected"
        if (text.hashCode() != reference(text)) return "hash after length of \"$text\""
        // A piece cut from a text whose hash is already kept hashes by its own text, whether it is
        // cut before or after its parent's hash was asked for.
        for (from in listOf(0, text.length / 3, text.length / 2)) {
            if (from < text.length && text[from].isLowSurrogate()) continue
            val tail = text.substring(from)
            if (tail.hashCode() != reference(tail)) return "hash of tail $from of \"$text\""
            if (tail.hashCode() != reference(tail)) return "second hash of tail $from of \"$text\""
            val head = text.substring(0, from)
            if (head.hashCode() != reference(head)) return "hash of head $from of \"$text\""
        }
    }
    val builder = StringBuilder("abc")
    val first = builder.toString()
    builder.append("defgh")
    if (first.hashCode() != reference("abc") || builder.toString().hashCode() != reference("abcdefgh")) {
        return "builder snapshots"
    }
    val zero = "\u0000"
    if (zero.hashCode() != 0 || zero.hashCode() != 0) return "zero hash"
    var collide = 0
    for (a in 'a'..'z') for (b in 'a'..'z') if ("$a$b".hashCode() == reference("$a$b")) collide++
    if (collide != 26 * 26) return "pairs $collide"
    return "OK"
}
