// A safe call that is the last statement of a lambda coerced to `Unit` infers its own result as
// `Unit` from that coercion, as the call written without `?.` does: the inner lambda's value is
// dropped, not typed as its own last call.
fun sinkOf(items: MutableList<String>, key: String?) {
    key?.let {
        items.add("-i")
        items.add(it)
    }
}

fun built(key: String?): List<String> =
    buildList {
        key?.let {
            add("-i")
            add(it)
        }
    }

fun applied(key: String?, out: StringBuilder): StringBuilder =
    out.apply {
        key?.let {
            append("a")
            append(it)
        }
    }

fun nested(first: String?, second: String?, items: MutableList<String>) {
    run {
        first?.let { one ->
            second?.let { two ->
                items.add(one)
                items.add(two)
            }
        }
    }
}

fun asValue(key: String?, items: MutableList<String>): Boolean? =
    key?.let {
        items.add("v")
        items.add(it)
    }

fun nullableTail(key: String?, items: MutableList<String>): String? =
    key?.let {
        items.add(it)
        if (it.isEmpty()) null else it
    }

fun box(): String {
    val items = mutableListOf<String>()
    sinkOf(items, "k")
    sinkOf(items, null)
    if (items != listOf("-i", "k")) return "Fail: sink $items"
    if (built("x") != listOf("-i", "x") || built(null) != emptyList<String>()) return "Fail: built"
    val out = StringBuilder()
    if (applied("z", out).toString() != "az" || applied(null, out).toString() != "az") return "Fail: applied"
    val pairs = mutableListOf<String>()
    nested("a", "b", pairs)
    nested("a", null, pairs)
    nested(null, "b", pairs)
    if (pairs != listOf("a", "b")) return "Fail: nested $pairs"
    val values = mutableListOf<String>()
    if (asValue("q", values) != true || asValue(null, values) != null) return "Fail: value"
    if (values != listOf("v", "q")) return "Fail: values $values"
    val tail = mutableListOf<String>()
    if (nullableTail("", tail) != null || nullableTail("m", tail) != "m" || nullableTail(null, tail) != null) {
        return "Fail: tail"
    }
    if (tail != listOf("", "m")) return "Fail: tail items $tail"
    return "OK"
}
