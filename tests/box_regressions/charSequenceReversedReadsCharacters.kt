// Reversing a CharSequence reads its characters through length and get rather than toString().
class Tagged(private val text: String) : CharSequence {
    override val length: Int get() = text.length
    override fun get(index: Int): Char = text[index]
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        Tagged(text.substring(startIndex, endIndex))

    override fun toString(): String = "Tagged($text)"
}

fun flip(value: CharSequence): String = value.reversed().toString()

fun box(): String {
    val delegated: CharSequence = object : CharSequence by "KO" {
        override fun toString(): String = "wrong"
    }
    if (delegated.reversed().toString() != "OK") return "FAIL: delegated: ${delegated.reversed()}"
    val tagged = flip(Tagged("hello"))
    if (tagged != "olleh") return "FAIL: own class: $tagged"
    val direct = Tagged("ab").reversed().toString()
    if (direct != "ba") return "FAIL: class receiver: $direct"
    if ("abc".reversed() != "cba") return "FAIL: String"
    if (flip("abc") != "cba") return "FAIL: String as CharSequence"
    if (flip(StringBuilder("abc")) != "cba") return "FAIL: StringBuilder"
    if (flip(Tagged("")) != "") return "FAIL: empty"
    return "OK"
}
