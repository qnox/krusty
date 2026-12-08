private var trace = ""

fun note(value: String): String {
    trace += value
    return value
}

interface Computed {
    companion object {
        val value get() = "O"
        init { note("C") }
    }
}

interface Stored {
    companion object {
        val first = note("S")
        init { note("I") }
        val second = note("T")
    }
}

interface Constants {
    companion object {
        const val value = "K"
        init { note("K") }
        fun read() = value
    }
}

interface Fieldless {
    companion object {
        fun value() = "F"
        init {
            note(object {
                override fun toString() = Fieldless.value()
            }.toString())
        }
    }
}

fun box(): String {
    if (Computed.value != "O" || trace != "C") return trace
    if (Stored.first + Stored.second != "ST" || trace != "CSIT") return trace
    if (Constants.read() != "K" || trace != "CSITK") return trace
    if (Fieldless.value() != "F" || trace != "CSITKF") return trace
    return "OK"
}
