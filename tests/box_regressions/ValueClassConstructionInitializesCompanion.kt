// WITH_STDLIB
// Constructing a value class runs its companion's initialization, even where the construction is
// only the stored value.
val log = StringBuilder()

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tagged(val raw: Int) {
    companion object {
        init { log.append("c") }
        val zero = 0
    }
}

fun box(): String {
    log.append("a")
    val tagged = Tagged(5)
    log.append("b")
    if (tagged.raw != 5) return "value ${tagged.raw}"
    if (log.toString() != "acb") return "order $log"
    return "OK"
}
