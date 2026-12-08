// A SAM constructor whose type argument is inferred from a projected expected type constructs the
// interface at the projection's bound: `sortWith(Comparator { … })` builds a `Comparator<String>`
// whose method the lambda implements directly, not a `Comparator<in String>`. An `out` or star
// projection leaves the argument to the lambda: `Source { "out" }` is a `Source<String>`.
fun interface Sink<in T> { fun put(value: T): String }
fun interface Source<out T> { fun get(): T }
fun interface Both<T> { fun map(value: T): T }

fun <T> sinkAll(sink: Sink<T>, value: T): String = sink.put(value)
fun readOut(source: Source<out CharSequence>): String = source.get().toString()
fun mapStar(both: Both<*>): Boolean = both is Both<*>

fun box(): String {
    val words = arrayOf("zz", "a", "yyy")
    words.sortWith(Comparator { x, y -> x.length - y.length })
    if (words.joinToString(",") != "a,zz,yyy") return "sortWith: ${words.joinToString(",")}"
    val sorted = listOf("bb", "a", "ccc").sortedWith(Comparator { x, y -> y.length - x.length })
    if (sorted.joinToString(",") != "ccc,bb,a") return "sortedWith: $sorted"
    val local: Comparator<in String> = Comparator { x, y -> x.length - y.length }
    if (local.compare("a", "bb") >= 0) return "local"
    val longest = listOf("a", "bbb", "cc").maxWithOrNull(Comparator { x, y -> x.length - y.length })
    if (longest != "bbb") return "maxWithOrNull: $longest"
    val put = sinkAll(Sink { value: Int -> "v$value" }, 4)
    if (put != "v4") return "in: $put"
    val read = readOut(Source { "out" })
    if (read != "out") return "out: $read"
    if (!mapStar(Both { value: Int -> value + 1 })) return "star"
    return "OK"
}
