interface Collector {
    fun emit(): String
}

inline fun transform(crossinline block: (String) -> String): Collector = object : Collector {
    override fun emit(): String = block("t")
}

inline fun mapped(crossinline block: (String) -> String): Collector = object : Collector {
    val inner = transform { block(it) + "l" }

    override fun emit(): String = inner.emit() + "m"
}

fun viaMapped(): String = mapped { "c" + it }.emit()

fun box(): String = if (viaMapped() == "ctlm") "OK" else "FAIL: " + viaMapped()
