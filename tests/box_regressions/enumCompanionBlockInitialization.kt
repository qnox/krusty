// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

private var order = ""

private fun record(label: String): String {
    order += label
    return label
}

private fun observeCompanion(value: Any?): String = record(if (value == null) "N" else "X")

private interface Parent {
    companion {
        val marker = record("I")
    }

    fun inherited() = "inherited"
}

private enum class Sample(val tag: String) : Parent {
    A(record("A"));

    companion {
        val before = observeCompanion(Sample.Companion) + record("B")
    }

    companion object {
        val during = record("C")
    }

    companion {
        val after = record("D")
        fun touch() = "touch"
    }
}

fun box(): String {
    if (Sample.touch() != "touch") return "block function"
    if (order != "IANBCD") return "order: $order"
    if (Sample.A.tag != "A" || Sample.before != "NB" || Sample.after != "D") return "static read"
    if (Sample.Companion.during != "C") return "companion"
    return "OK"
}
