// A nullable function value passed where a nullable fun interface is expected: `null` stays
// `null`, and a function or a lambda literal becomes the interface and still runs.
fun interface Step {
    fun advance()
}

var position = 0

fun advanceIfPresent(step: Step?): String {
    if (step == null) return "absent"
    step.advance()
    return "ran"
}

fun stepOrNull(present: Boolean): (() -> Unit)? =
    if (present) { { position += 10 } } else null

fun box(): String {
    val absent = advanceIfPresent(stepOrNull(false))
    if (absent != "absent" || position != 0) return "Fail absent function: $absent, $position"
    val ran = advanceIfPresent(stepOrNull(true))
    if (ran != "ran" || position != 10) return "Fail present function: $ran, $position"
    if (advanceIfPresent(null) != "absent") return "Fail null literal"
    val literal = advanceIfPresent { position += 1 }
    if (literal != "ran" || position != 11) return "Fail lambda literal: $literal, $position"
    return "OK"
}
