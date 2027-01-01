// WITH_STDLIB

// An object handed to an abstract member may live in the caller's frame only when no override keeps
// it. One override here stores its argument, so every call through the base class must still see
// an object that outlives the call.

private class Span(val name: String) {
    var count = 0
    var label = ""
}

private abstract class Engine {
    abstract fun start(span: Span)
    abstract fun end(span: Span)
}

private class Counting : Engine() {
    var total = 0
    override fun start(span: Span) { span.count += 1; total += span.name.length }
    override fun end(span: Span) { span.label = span.name + span.count }
}

private class Keeping : Engine() {
    val kept = ArrayList<Span>()
    override fun start(span: Span) { span.count += 1 }
    override fun end(span: Span) { kept.add(span) }
}

private fun run(engine: Engine, name: String): Int {
    val span = Span(name)
    val same = span
    engine.start(same)
    engine.end(span)
    return span.count
}

private fun run2(engine: Engine, name: String): String {
    val span = Span(name)
    engine.start(span)
    engine.end(span)
    return span.label
}

// A property initializer and an init block run even when the object never leaves its function.
private class Seeded { var n = 7; var log = ""; init { log += "init" } }

private class Plain { var n = 7 }

private fun plainRead(): Int { val c = Plain(); return c.n }

private fun seeded(): String { val c = Seeded(); c.n += 1; return "${c.n}${c.log}" }

fun box(): String {
    if (plainRead() != 7) return "FAIL plain ${plainRead()}"
    if (seeded() != "8init") return "FAIL seeded ${seeded()}"
    val counting = Counting()
    var sum = 0
    for (i in 0 until 3) sum += run(counting, "a$i")
    if (sum != 3 || counting.total != 6) return "FAIL counting $sum ${counting.total}"
    if (run2(counting, "x") != "x1") return "FAIL label"

    val keeping = Keeping()
    for (i in 0 until 3) run(keeping, "k$i")
    if (keeping.kept.size != 3) return "FAIL kept size ${keeping.kept.size}"
    val names = keeping.kept.map { it.name + it.count }
    if (names != listOf("k01", "k11", "k21")) return "FAIL kept $names"
    return "OK"
}
