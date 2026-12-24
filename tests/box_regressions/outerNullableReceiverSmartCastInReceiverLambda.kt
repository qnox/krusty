class Target {
    var value = 0
}

class Reader {
    fun String.measure(offset: Int = 0): Int = length + offset

    fun String?.fill(): Target {
        if (this == null) return Target()
        return Target().apply { value = measure() }
    }

    fun String?.fillWithOffset(): Int {
        if (this == null) return -1
        return with(Target()) { measure(10) }
    }

    fun run(text: String?): Int = text.fill().value

    fun runWithOffset(text: String?): Int = text.fillWithOffset()
}

fun box(): String {
    val reader = Reader()
    if (reader.run("abc") != 3) return "fail apply: ${reader.run("abc")}"
    if (reader.run(null) != 0) return "fail null: ${reader.run(null)}"
    if (reader.runWithOffset("abcd") != 14) return "fail with: ${reader.runWithOffset("abcd")}"
    return "OK"
}
