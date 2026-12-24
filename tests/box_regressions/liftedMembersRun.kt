OPTIONAL_JVM_INLINE_ANNOTATION
value class Text(val v: String) {
    fun lazyCopy(): Lazy<String> = lazy { v + "!" }

    fun measured(): Int {
        fun plus(x: Int) = x + v.length
        return plus(1)
    }

    fun counter(): () -> Int = { v.length }
}

fun box(): String {
    val text = Text("ab")
    val got = text.lazyCopy().value + text.measured() + text.counter()()
    return if (got == "ab!32") "OK" else got
}
