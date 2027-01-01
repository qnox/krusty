// A call whose lambda returns an unconstrained producer (`run { make() }`) leaves that producer's
// variable open, so a sibling branch of the `if`/`try`/`when` solves it: `make` is `String` here.
fun <T> make(): T = "OK" as T

var flag = true

fun fromIf(): String {
    val value = if (flag) { run { make() } } else ""
    return value
}

fun fromTry(): String {
    val value = try { run { make() } } catch (e: Exception) { "" }
    return value
}

fun fromWhen(): String {
    val value = when {
        flag -> run { make() }
        else -> ""
    }
    return value
}

fun box(): String {
    if (fromIf() != "OK") return "fail if"
    if (fromTry() != "OK") return "fail try"
    if (fromWhen() != "OK") return "fail when"
    return "OK"
}
