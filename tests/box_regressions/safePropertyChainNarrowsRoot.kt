data class Entry(val start: Int?, val step: Int)
fun evaluate(entry: Entry?): Int? = entry?.start?.plus(entry.step)

class ComputedEntry(val step: Int) {
    val start: Int? get() = 20
}
fun computed(entry: ComputedEntry?): Int? = entry?.start?.plus(entry.step)

class MutableEntry(var start: Int?, val step: Int)
fun mutable(entry: MutableEntry?): Int? = entry?.start?.plus(entry.step)

class Source(val entry: Entry?, val step: Int)
fun aliased(source: Source?): Int? {
    val alias = source?.entry
    return alias?.start?.plus(source.step)
}

fun box(): String {
    if (evaluate(Entry(20, 22)) != 42 || evaluate(null) != null || evaluate(Entry(null, 22)) != null) {
        return "stable property"
    }
    if (computed(ComputedEntry(22)) != 42 || computed(null) != null) return "computed property"
    if (aliased(Source(Entry(20, 0), 22)) != 42 || aliased(null) != null ||
        aliased(Source(null, 22)) != null
    ) return "aliased property"
    val entry = MutableEntry(20, 22)
    if (mutable(entry) != 42 || mutable(null) != null) return "mutable property"
    entry.start = null
    return if (mutable(entry) == null) "OK" else "updated property"
}
