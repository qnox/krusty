fun entryValue(e: Map.Entry<String, Int>?): Int = e?.value ?: 0

fun pairSecond(p: Pair<String, Int>?): Int = p?.second ?: -1

fun firstMatch(m: Map<String, Int>, key: String): Int =
    m.entries.firstOrNull { it.key == key }?.value ?: -1

fun box(): String {
    val m = mapOf("a" to 1, "b" to 2)
    val got = listOf(
        entryValue(m.entries.first()),
        entryValue(null),
        pairSecond("x" to 5),
        pairSecond(null),
        firstMatch(m, "b"),
        firstMatch(m, "z"),
    )
    if (got != listOf(1, 0, 5, -1, 2, -1)) return "fail $got"
    return boxSecond()
}

class Overrides(val exclude: Set<String>)

fun overrides(name: String): Overrides? = if (name == "a") Overrides(setOf("x")) else null

fun excludedByLet(name: String, field: String): Boolean =
    overrides(name)?.let { field in it.exclude } ?: false

fun parsedFlag(text: String?): Boolean = text?.toBoolean() ?: false

fun blankOrTrue(parsed: Triple<String, String, String?>): Boolean = parsed.third?.isNotBlank() ?: true

fun chained(map: Map<String, Pair<String, Number>>, key: String): Int = map[key]?.second?.toInt() ?: 40960

class E(val i: Int) {
    fun calc(x: Int): Int = i + x
}

fun multilineEntryValue(e: Map.Entry<String, Int>?): Int =
    e
        ?.value
        ?: 0

fun multilineKnownScalar(): Int {
    val e: E? = E(4)
    val v = e
        ?.i
        ?: -1
    return v
}

fun multilineCallArg(e: E?): Int {
    val v = e?.calc(
        1
    ) ?: 0
    return v
}

fun d3(e: E?) {
    e?.i ?: return
    println()
}

fun o1(e: E?) {
    do {
        e?.i ?: break
    } while (false)
}

fun o6(e: E?, x: Int) {
    for (k in 0..x) {
        println()
        e?.i ?: return
    }
}

fun boxSecond(): String {
    d3(E(1))
    d3(null)
    o1(E(1))
    o1(null)
    o6(E(1), 1)
    o6(null, 1)
    val ok = excludedByLet("a", "x") && !excludedByLet("a", "y") && !excludedByLet("b", "x") &&
        parsedFlag("true") && !parsedFlag(null) && blankOrTrue(Triple("a", "b", null)) &&
        !blankOrTrue(Triple("a", "b", " ")) && chained(mapOf("k" to ("v" to 7)), "k") == 7 &&
        chained(emptyMap(), "k") == 40960 &&
        multilineEntryValue(mapOf("k" to 3).entries.first()) == 3 &&
        multilineEntryValue(null) == 0 &&
        multilineKnownScalar() == 4 &&
        multilineCallArg(E(5)) == 6 &&
        multilineCallArg(null) == 0
    return if (ok) "OK" else "fail guarded shapes"
}
