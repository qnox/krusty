// A `when` subject that is a local `var` keeps the value it had before the candidate ran, and the
// candidate's write does not make the subject non-null in the branch: an inlined `run` candidate
// clears the variable, so the branch must read `null`. A candidate that is a call is typed on its
// own, so `run { "yes" }` is a `String` and proves a stable subject non-null.
private fun clearedByCandidate(value: String?): String {
    var current = value
    return when (current) { run { current = null; "yes" } -> current ?: "cleared"; else -> "-" }
}

private fun provenByCandidate(value: String?): Int =
    when (value) { run { "yes" } -> value.length; else -> -1 }

fun box(): String {
    if (clearedByCandidate("yes") != "cleared") return "write in candidate"
    if (clearedByCandidate("no") != "-" || clearedByCandidate(null) != "-") return "other subjects"
    if (provenByCandidate("yes") != 3 || provenByCandidate("no") != -1 || provenByCandidate(null) != -1) {
        return "proven non-null"
    }
    return "OK"
}
