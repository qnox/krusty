// A library class implements `CharSequence` with a `length` read from its own state. Read through the
// interface, its length, emptiness and characters are the class's own.
// MODULE: lib
class Collected : CharSequence {
    private val chars = CharArray(16)
    private var count = 0

    override val length: Int get() = count

    override fun get(index: Int): Char = chars[index]

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        chars.concatToString(startIndex, endIndex)

    fun add(c: Char) {
        chars[count++] = c
    }
}

// MODULE: main(lib)
fun describe(text: CharSequence): String =
    "empty=" + text.isEmpty() + " length=" + text.length + (if (text.isNotEmpty()) " first=" + text[0] else "")

fun box(): String {
    val collected = Collected()
    val before = describe(collected)
    if (before != "empty=true length=0") return "FAIL: before: $before"
    collected.add('H')
    collected.add('i')
    val after = describe(collected)
    if (after != "empty=false length=2 first=H") return "FAIL: after: $after"
    if (collected.subSequence(0, 2).toString() != "Hi") return "FAIL: subSequence"
    return "OK"
}
