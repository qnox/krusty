// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: JVM classfile layout for terminal static initializer steps.
// LANGUAGE: +CompanionBlocks +CompanionExtensions

private var trace = ""

private fun record(value: String): String {
    trace += value
    return value
}

private class TerminalClass {
    companion {
        val terminal: String = throw IllegalStateException("class")
        val later = record("class store")
    }

    companion object {
        init { record("class companion") }
    }
}

private enum class TerminalEnum(val value: String) {
    ENTRY(record("entry;"));

    companion {
        val terminal: String = throw IllegalStateException("enum")
        val later = record("enum store")
    }

    companion object {
        init { record("enum companion") }
    }
}

private fun causedBy(expected: String, read: () -> Any?): Boolean =
    try {
        read()
        false
    } catch (failure: Throwable) {
        failure.cause?.message == expected
    }

fun box(): String {
    if (!causedBy("class") { TerminalClass.later }) return "class initialized"
    if (!causedBy("enum") { TerminalEnum.ENTRY }) return "enum initialized"
    return if (trace == "entry;") "OK" else trace
}
