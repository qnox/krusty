// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

private var order = ""

private fun record(label: String): String {
    order += label
    return label
}

private fun labelFor(companion: Any?): String = record(if (companion == null) "N" else "X")

private enum class Ordered(val tag: String) {
    ENTRY(record("E"));

    companion {
        val before = labelFor(Ordered.Companion)
        val next = run {
            record("B")
        }
    }

    companion object {
        init {
            record("C")
        }
    }

    companion {
        val after = record("A")
    }
}

fun box(): String {
    if (Ordered.after != "A" || Ordered.ENTRY.tag != "E") return "access"
    return if (order == "ENBCA") "OK" else order
}
