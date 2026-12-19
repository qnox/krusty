// The bridge read is branchy, so an earlier operand must be spilled before the guard's join.

class Outer {
    fun read(prefix: String) = prefix + str

    fun go(): String {
        Companion.init()
        return read("O")
    }

    private companion object {
        private lateinit var str: String
        fun init() { str = "K" }
    }
}

fun box(): String {
    val value = Outer().go()
    return if (value == "OK") "OK" else "fail: $value"
}
