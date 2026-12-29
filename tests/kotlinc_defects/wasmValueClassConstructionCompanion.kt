// LANGUAGE: +FullValueClasses
// Constructing a value class runs its companion's initialization, even where the construction is
// only the stored value. kotlinc-wasm 2.4 never runs it for the construction.
val log = StringBuilder()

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
