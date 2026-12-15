class Sink {
    val lines = ArrayList<String>()
    fun d(throwable: Throwable? = null, message: () -> String) { lines.add("lazy:" + message()) }
    fun d(tag: String, message: () -> String) { lines.add(tag + ":" + message()) }
}

object Log {
    val sink = Sink()
    fun debug(message: Any) = sink.d { message.toString() }
    fun debug(message: () -> Any) = sink.d { message().toString() }
}

fun box(): String {
    Log.debug("a")
    Log.debug { "b" }
    if (Log.sink.lines != listOf("lazy:a", "lazy:b")) return "fail: " + Log.sink.lines
    return "OK"
}
