private fun result(throws: Boolean): String {
    var text = ""
    try {
        if (throws) throw IllegalStateException()
        text = "O"
    } catch (e: IllegalStateException) {
        text = "O"
    } finally {
        return text + "K"
    }
}

fun box(): String = if (result(false) == "OK") result(true) else "normal exit"
