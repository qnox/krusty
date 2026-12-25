// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: delegating `CharSequence` and `Map.Entry` forwards each Kotlin property through
// its JVM getter and a bridge method, a class shape that exists only on the JVM. Native and Wasm do
// not yet emit the delegated `length` getter of a library `CharSequence` at all.

interface Action {
    fun run(): String
}

class Both : CharSequence by "ab", Action {
    override fun run(): String = "run"
}

class Text(private val value: CharSequence) : CharSequence by value

class Entry(private val entry: Map.Entry<String, Int>) : Map.Entry<String, Int> by entry

fun box(): String {
    val both = Both()
    if (both.length != 2 || both[1] != 'b' || both.subSequence(0, 1).toString() != "a" || both.run() != "run") {
        return "Fail both"
    }
    val text: CharSequence = Text("OK")
    if (text.length != 2 || text[0] != 'O' || text.subSequence(1, 2).toString() != "K") return "Fail text"
    val entry: Map.Entry<String, Int> = Entry(mapOf("k" to 3).entries.first())
    if (entry.key != "k" || entry.value != 3) return "Fail entry"
    return "OK"
}
