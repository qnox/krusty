// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

private var initialization = ""

private class Holder {
    companion {
        val marker = run { initialization += "H"; "ready" }
        lateinit var stored: String
    }

    class Writer {
        fun write() { stored = "OK" }
        fun read() = stored
    }
}

fun box(): String {
    val writer = Holder.Writer()
    if (initialization.isNotEmpty()) return "construction: $initialization"
    writer.write()
    if (initialization != "H") return "assignment: $initialization"
    return writer.read()
}
