// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

private var trace = ""

private fun record(value: String): String {
    trace += value
    return value
}

private interface TerminalInterface {
    companion object {
        init { throw IllegalStateException("interface") }
    }

    companion {
        val later = record("interface store")
    }
}

fun box(): String {
    val result = try {
        TerminalInterface.later
    } catch (failure: Throwable) {
        if (failure.cause?.message == "interface") "OK" else failure.toString()
    }
    return if (trace.isEmpty()) result else trace
}
