// Membership in a range the stdlib's `Comparable` `rangeTo` builds compares the value with both
// bounds through `Comparable.compareTo`, in a library's inline body expanded in another module as
// in a body of its own: the value is the receiver of both calls, and the bounds and the value are
// evaluated once, in their written order.
// MODULE: lib
class Log {
    var text = ""
}

class Version(val major: Int, private val log: Log) : Comparable<Version> {
    override fun compareTo(other: Version): Int {
        log.text += "$major:${other.major} "
        return major.compareTo(other.major)
    }
}

inline fun <T : Comparable<T>> T.within(low: T, high: T): Boolean = this in low..high

inline fun <T : Comparable<T>> T.outside(low: T, high: T): Boolean = this !in low..high

fun wordBetween(word: String, low: String, high: String): Boolean = word in low..high

// MODULE: main(lib)
fun box(): String {
    val log = Log()
    var order = ""
    fun version(major: Int): Version {
        order += major
        return Version(major, log)
    }
    val results = listOf(
        version(2).within(version(1), version(3)),
        version(4).within(version(1), version(3)),
        version(0).outside(version(1), version(3)),
        "m".within("a", "z"),
        "M".within("a", "z"),
        wordBetween("kotlin", "java", "scala"),
        wordBetween("rust", "java", "kotlin"),
    )
    val expected = listOf(true, false, true, true, false, true, false)
    if (results != expected) return "results $results"
    if (order != "213413013") return "order $order"
    if (log.text != "2:1 2:3 4:1 4:3 0:1 ") return "log ${log.text}"
    return "OK"
}
