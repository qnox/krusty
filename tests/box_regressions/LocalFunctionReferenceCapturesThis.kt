// A reference to a local function that reads a member of the enclosing class captures the
// instance, as it captures a local value: the reference class keeps it in `this$0` and passes it
// as `$receiver`.
class Bound(private val limit: Int, private val label: String) {
    fun below(): (Int) -> Boolean {
        fun within(value: Int): Boolean = value < limit
        return ::within
    }

    fun both(extra: Int): (Int) -> String {
        fun describe(value: Int): String = label + (value + extra + limit)
        return ::describe
    }
}

fun box(): String {
    val bound = Bound(3, "n")
    val below = bound.below()
    if (!below(2) || below(3)) return "below"
    val both = bound.both(10)
    if (both(1) != "n14") return both(1)
    return "OK"
}
