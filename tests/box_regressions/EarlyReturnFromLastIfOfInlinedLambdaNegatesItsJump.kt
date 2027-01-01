// `return@x` as the whole body of a last `if` in an inlined lambda jumps over nothing: the two
// labels the inline call leaves after it are one node once kotlinc normalizes them, so the
// conditional jump over the `goto` is negated.
fun viaRun(key: String, items: MutableList<String>) {
    key.run {
        if (this == "stop") return@run
    }
}

fun viaLet(key: String, items: MutableList<String>) {
    key.let {
        if (it == "stop") return@let
    }
}

fun viaLetWithWork(key: String, items: MutableList<String>) {
    key.let {
        if (it == "stop") {
            items.add(it)
            return@let
        }
    }
}

fun box(): String {
    val items = mutableListOf<String>()
    viaRun("stop", items)
    viaLet("stop", items)
    viaLetWithWork("stop", items)
    viaLetWithWork("go", items)
    return if (items == listOf("stop")) "OK" else "Fail: $items"
}
