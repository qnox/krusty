fun caught(text: String, log: StringBuilder) {
    text.let {
        try {
            log.append(it)
        } catch (e: IllegalStateException) {
            log.append("caught")
        } finally {
            it.also { last -> log.append(last) }
        }
    }
}

fun box(): String {
    val log = StringBuilder()
    caught("O", log)
    return if (log.toString() == "OO") "OK" else log.toString()
}
