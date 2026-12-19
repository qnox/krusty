OPTIONAL_JVM_INLINE_ANNOTATION value class Meters private constructor(val v: Int) {
    private constructor(a: Int, b: Int) : this(a + b)

    companion object {
        fun of(v: Int): Meters = Meters(v)
        fun sum(a: Int, b: Int): Meters = Meters(a, b)
        fun later(v: Int): () -> Meters = { Meters(v * 2) }
    }

    class Maker {
        fun make(v: Int): Meters = Meters(v)
    }

    fun described(): Any = object {
        override fun toString(): String = Meters(v + 1).v.toString()
    }
}

fun box(): String {
    val got = "" + Meters.of(3).v + Meters.sum(1, 2).v + Meters.later(4)().v +
        Meters.Maker().make(5).v + Meters.of(6).described()
    return if (got == "33857") "OK" else got
}
