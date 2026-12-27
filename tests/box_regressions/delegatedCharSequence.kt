interface Action {
    fun run(): String
}

class Both : CharSequence by "ab", Action {
    override fun run(): String = "run"
}

class Text(private val value: CharSequence) : CharSequence by value

fun box(): String {
    val both = Both()
    if (both.length != 2 || both[1] != 'b' || both.subSequence(0, 1).toString() != "a" || both.run() != "run") {
        return "Fail both"
    }
    val text: CharSequence = Text("OK")
    if (text.length != 2 || text[0] != 'O' || text.subSequence(1, 2).toString() != "K") return "Fail text"
    return "OK"
}
