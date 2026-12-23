interface Described {
    fun describe(): String
    fun count(): Int
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val v: String) : Described, Comparable<Text> {
    override fun describe(): String {
        val q = "'"
        return q + v + q
    }

    override fun count(): Int =
        v.length +
            0

    override fun compareTo(other: Text): Int {
        val a = v.length
        return a - other.v.length
    }
}

fun box(): String {
    val text = Text("ab")
    val got = text.describe() + text.count() + text.compareTo(Text("a"))
    return if (got == "'ab'21") "OK" else got
}
