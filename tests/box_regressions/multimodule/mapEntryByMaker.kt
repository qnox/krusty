// A `Map.Entry` call reaches the implementation of whoever made the entry. The library declares an
// entry class of its own, and this unit also reads the entries a `HashMap` makes, so a
// `Map.Entry`-typed receiver may be either, and each answers through its own members.
// MODULE: lib
class Pairing(override val key: String, override val value: Int) : Map.Entry<String, Int>

fun pairing(key: String, value: Int): Map.Entry<String, Int> = Pairing(key, value)

// MODULE: main(lib)
fun describe(entry: Map.Entry<String, Int>): String {
    val (key, value) = entry
    return entry.key + entry.value + "/" + key + value + "/" + entry.component1() + entry.component2()
}

fun box(): String {
    val made = HashMap<String, Int>()
    made["a"] = 1
    val runtime = describe(made.entries.first())
    if (runtime != "a1/a1/a1") return "Fail runtime entry: $runtime"
    val program = describe(pairing("b", 2))
    if (program != "b2/b2/b2") return "Fail program entry: $program"
    var seen = ""
    for (entry in listOf(pairing("c", 3), made.entries.first())) seen += entry.key + entry.value
    if (seen != "c3a1") return "Fail loop: $seen"
    return "OK"
}
