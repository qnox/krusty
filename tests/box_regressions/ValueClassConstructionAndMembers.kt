// WITH_STDLIB
// A value class constructor that only keeps its argument, one that also runs an `init` block, and
// members, operators and boxed uses of both.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Plain(val raw: Long) {
    operator fun plus(other: Plain) = Plain(raw + other.raw)
    operator fun compareTo(other: Plain) = raw.compareTo(other.raw)
    fun doubled() = Plain(raw * 2)
    override fun toString() = "Plain($raw)"
}

var initRuns = 0

OPTIONAL_JVM_INLINE_ANNOTATION
value class Checked(val raw: Int) {
    init {
        initRuns++
        require(raw >= 0) { "negative" }
    }
    fun next() = Checked(raw + 1)
}

fun <T> identity(value: T): T = value

fun box(): String {
    var total = Plain(0)
    for (i in 1..10) total += Plain(i.toLong()).doubled()
    if (total.raw != 110L) return "sum ${total.raw}"
    if (!(Plain(3) < Plain(4))) return "compare"
    if (identity(Plain(7)).toString() != "Plain(7)") return "boxed ${identity(Plain(7))}"
    val list = listOf(Plain(1), Plain(2))
    if (list.sumOf { it.raw } != 3L) return "list"
    if (Plain(5) != Plain(5) || Plain(5).hashCode() != Plain(5).hashCode()) return "equality"
    val nullable: Plain? = if (total.raw > 0) Plain(9) else null
    if (nullable?.raw != 9L) return "nullable"

    initRuns = 0
    val c = Checked(1).next().next()
    if (c.raw != 3 || initRuns != 3) return "init ${c.raw} $initRuns"
    try {
        Checked(-1)
        return "no exception"
    } catch (e: IllegalArgumentException) {
        if (e.message != "negative") return "message ${e.message}"
    }
    return "OK"
}
