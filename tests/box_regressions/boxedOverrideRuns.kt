interface Described {
    fun describe(): String
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val v: String) : Described {
    override fun toString(): String =
        "<" + v + ">"

    override fun describe(): String = "'" + v + "'"
}

fun box(): String {
    val text = Text("ab")
    val got = text.toString() + text.describe()
    return if (got == "<ab>'ab'") "OK" else got
}
