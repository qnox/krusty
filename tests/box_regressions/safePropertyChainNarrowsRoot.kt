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

open class Amount(val number: Int?)
class DetailedAmount(number: Int?, val extra: Int) : Amount(number)
class Holder(val child: Amount?)

fun refined(holder: Holder): Int? =
    if (holder.child is DetailedAmount) holder.child?.number?.plus(holder.child.extra) else null

fun refinedAlias(holder: Holder): Int? {
    val alias = holder.child?.number
    return if (holder.child is DetailedAmount) alias?.plus(holder.child.extra) else null
}

fun box(): String {
    if (evaluate(Entry(20, 22)) != 42 || evaluate(null) != null || evaluate(Entry(null, 22)) != null) {
        return "stable property"
    }
    if (computed(ComputedEntry(22)) != 42 || computed(null) != null) return "computed property"
    if (aliased(Source(Entry(20, 0), 22)) != 42 || aliased(null) != null ||
        aliased(Source(null, 22)) != null
    ) return "aliased property"
    if (refined(Holder(DetailedAmount(20, 22))) != 42 ||
        refined(Holder(DetailedAmount(null, 22))) != null || refined(Holder(Amount(20))) != null
    ) return "refined property"
    if (refinedAlias(Holder(DetailedAmount(20, 22))) != 42 ||
        refinedAlias(Holder(DetailedAmount(null, 22))) != null || refinedAlias(Holder(Amount(20))) != null
    ) return "refined property through alias"
    val entry = MutableEntry(20, 22)
    if (mutable(entry) != 42 || mutable(null) != null) return "mutable property"
    entry.start = null
    return if (mutable(entry) == null) "OK" else "updated property"
}
