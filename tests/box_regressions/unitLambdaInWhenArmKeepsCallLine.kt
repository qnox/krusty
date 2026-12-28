// A `when` arm that is an inlined call whose lambda ends in a `Unit` statement writes the call's
// line again before the `Unit` it yields, as kotlinc resets the line in effect after an inlined
// body.
class Sink : AutoCloseable {
    var size = 0

    fun write(count: Int) {
        size += count
    }

    override fun close() {}
}

fun returned(flag: Boolean): Any {
    var c = 0
    return when {
        flag -> run { c = 1 }
        else -> "x"
    }
}

fun declared(flag: Boolean): Any {
    var c = 0
    val v: Any =
        when {
            flag -> run { c = 1 }
            else -> "x"
        }
    return v
}

// A `Unit` nothing consumes marks no line after the inlined call.
fun closeAfterWrite(output: Sink, text: String) {
    output.use { it.write(text.length) }
}

fun afterPrint(output: Sink, bytes: ByteArray) {
    println(1)
    output.use { it.write(bytes.size) }
}

fun inWhenStatement(output: Sink, bytes: ByteArray, flag: Boolean) {
    when {
        flag -> output.use { it.write(bytes.size) }
        else -> println(2)
    }
}

fun inSamLambda(output: Sink, bytes: ByteArray): Task =
    Task {
        output.use { it.write(bytes.size) }
    }

// A safe call's nullable result is materialized for its join, so the call's line resumes before the
// `Unit` of an inlined selector even where the safe call is a statement.
fun safeLetInWhen(item: String?, sink: MutableList<String>, flag: Boolean) {
    for (round in 0..1) {
        when {
            flag -> item?.let { sink.add(it); sink.add("$round") }
            else -> sink.add("else")
        }
    }
}

// A plain statement `?.let` keeps no resumption line: its `Unit` is dropped with the join.
fun safeLetStatement(source: Map<String, String?>, sink: MutableMap<String, String>) {
    for (entry in source) {
        val value = entry.value
        value?.let { sink[entry.key] = it }
        sink["seen"] = entry.key
    }
}

fun box(): String {
    if (returned(true) != Unit || returned(false) != "x") return "returned"
    if (declared(true) != Unit || declared(false) != "x") return "declared"
    val sink = Sink()
    closeAfterWrite(sink, "ok")
    if (sink.size != 2) return "closeAfterWrite"
    val again = Sink()
    afterPrint(again, byteArrayOf(1))
    inWhenStatement(again, byteArrayOf(2), true)
    inSamLambda(again, byteArrayOf(3)).run()
    if (again.size != 3) return "variants"
    val seen = mutableListOf<String>()
    safeLetInWhen("a", seen, true)
    if (seen != listOf("a", "0", "a", "1")) return "safeLetInWhen"
    val copied = mutableMapOf<String, String>()
    safeLetStatement(mapOf("k" to "v"), copied)
    if (copied != mapOf("k" to "v", "seen" to "k")) return "safeLetStatement"
    return "OK"
}

fun interface Task {
    fun run()
}
