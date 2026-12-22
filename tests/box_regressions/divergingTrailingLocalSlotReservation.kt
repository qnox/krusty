// WITH_STDLIB

class Runner {
    inline operator fun <T> invoke(block: () -> T): T = block()
}

inline fun inlineThrow(vararg values: String): String = TODO()

fun trailingInlineReturn(): String {
    val runner = Runner()
    val ok = "OK"
    val x = runner { return ok }
}

fun trailingInlineThrow() {
    val result = inlineThrow("a", "b")
}

fun trailingDirectThrow() {
    val dead = TODO()
}

fun trailingDeadElvis(): Int {
    val y: Int = inlineThrow("x").length
    return y
}

fun box(): String {
    val r = trailingInlineReturn()
    if (r != "OK") return "fail: $r"
    try {
        trailingInlineThrow()
        return "fail: no throw 1"
    } catch (_: NotImplementedError) {
    }
    try {
        trailingDirectThrow()
        return "fail: no throw 2"
    } catch (_: NotImplementedError) {
    }
    try {
        trailingDeadElvis()
        return "fail: no throw 3"
    } catch (_: NotImplementedError) {
    }
    return "OK"
}
