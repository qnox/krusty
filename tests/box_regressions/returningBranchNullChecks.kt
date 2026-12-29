// A branch that leaves the function still ends with kotlinc's jump past the other branches, so the
// checked value stays on the stack for the branch behind it.
class Boxed(val text: String) {
    fun leave(): Nothing = throw IllegalStateException(text)
}

fun bothReturn(value: Boxed?): String {
    if (value != null) return value.text else return "?"
}

fun whenBranches(value: Boxed?): String {
    when {
        value != null -> return value.text
        else -> return "?"
    }
}

fun Boxed?.receiver(): String {
    if (this != null) return text else return "?"
}

fun safeCallLeaves(value: Boxed?): String {
    value?.leave()
    return "?"
}

fun valueFollows(value: Boxed?): String {
    if (value != null) return value.text
    return "?"
}

fun throwing(value: Boxed?): String {
    if (value != null) return value.text else throw IllegalStateException("?")
}

fun box(): String {
    val present = Boxed("a")
    val results = bothReturn(present) + bothReturn(null) +
        whenBranches(present) + whenBranches(null) +
        present.receiver() + null.receiver() +
        safeCallLeaves(null) +
        valueFollows(present) + valueFollows(null) +
        throwing(present)
    return if (results == "a?a?a??a?a") "OK" else results
}
