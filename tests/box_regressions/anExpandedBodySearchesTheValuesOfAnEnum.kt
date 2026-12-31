enum class Answer(val reason: String) {
    FIRST("a"),
    OK("OK"),
    UNKNOWN("Fail");

    companion object {
        fun of(reason: String): Answer =
            Answer.values().firstOrDefault({ it.reason == reason }, UNKNOWN)
    }
}

inline fun <T> Array<out T>.firstOrDefault(predicate: (T) -> Boolean, default: T): T =
    firstOrNull(predicate) ?: default

fun box(): String {
    if (Answer.of("b") != Answer.UNKNOWN) return "Fail default"
    if (Answer.values().maxByOrNull { it.reason.length }?.reason != "Fail") return "Fail longest"
    if (Answer.values().count { it.reason.length == 2 } != 1) return "Fail count"
    return Answer.of("OK").reason
}
