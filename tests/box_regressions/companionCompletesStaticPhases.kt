// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

private var order = ""

private fun mark(step: String): String {
    order += step
    return step
}

private class Subject {
    companion {
        val before = mark("B")
    }

    companion object {
        val body = mark("O")
    }

    companion {
        val after = mark("A")
    }
}

fun box(): String {
    if (Subject.body != "O" || order != "BOA") return "companion: $order"
    if (Subject.before != "B" || Subject.after != "A" || order != "BOA") return "statics: $order"
    return "OK"
}
