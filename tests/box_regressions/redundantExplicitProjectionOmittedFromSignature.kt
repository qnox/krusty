class Holder(val items: List<out String>, var mutable: MutableList<out String>)

fun readOnly(c: List<out String>): List<out String> = c

fun iterated(a: Iterable<out String>, b: Collection<out CharSequence>): Iterable<out String> = a

fun mapped(m: Map<String, out Number>, s: Set<out String>) = m.size + s.size

fun consumer(c: Comparator<in Any>, d: Comparator<in String>, e: MutableList<in Any>) = c

fun box(): String {
    val h = Holder(listOf("a"), mutableListOf("b"))
    if (readOnly(h.items).single() != "a") return "fail readOnly"
    if (iterated(h.items, h.items).single() != "a") return "fail iterated"
    if (mapped(mapOf("k" to 1), setOf("s")) != 2) return "fail mapped"
    if (h.mutable.single() != "b") return "fail mutable"
    return "OK"
}
