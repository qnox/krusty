// WITH_STDLIB
// A hidden member of an implicit receiver does not type an inferred reference, is passed over for
// a farther declaration, and is still called when a suppression leaves nothing else to name.

class Hidden {
    var log = ""

    private fun pick(value: Int) = 1

    private fun append(value: String) {
        log += value
    }
}

class Partly {
    private fun pick(value: Int) = 3

    fun pick(value: String) = 4
}

fun pick(value: String) = 2

fun inferred() = Hidden().run { ::pick }

fun partly() = Partly().run { ::pick }

@Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")
fun suppressed(): String = Hidden().run {
    append("q")
    log
}

fun box(): String {
    val result = "${inferred()("x")}${partly()("x")}${suppressed()}"
    return if (result == "24q") "OK" else result
}
