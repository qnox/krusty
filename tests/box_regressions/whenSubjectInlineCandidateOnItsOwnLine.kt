// A `when` subject held in a temporary that is read once is folded away. kotlinc leaves a `nop`
// for each of the store and the load, so the line an inlined candidate starts on keeps its
// instruction. The candidate here starts on a line of its own.
private fun inlineCandidate(value: String?): String {
    return when (value) {
        run { "yes" } -> "eq"
        else -> "ne"
    }
}

private fun inlineCandidateAfterLiteral(value: String?): String {
    return when (value) {
        "x", run { "yes" } -> "eq"
        else -> "ne"
    }
}

private fun inlineCandidateOnVariable(value: String?): Int {
    val subject = value
    return when (subject) {
        run { "yes" } -> 1
        else -> 0
    }
}

fun box(): String {
    if (inlineCandidate("yes") != "eq" || inlineCandidate("no") != "ne" || inlineCandidate(null) != "ne") {
        return "inline candidate"
    }
    if (inlineCandidateAfterLiteral("x") != "eq" || inlineCandidateAfterLiteral("yes") != "eq" ||
        inlineCandidateAfterLiteral("no") != "ne"
    ) {
        return "candidate after a literal"
    }
    if (inlineCandidateOnVariable("yes") != 1 || inlineCandidateOnVariable(null) != 0) return "variable subject"
    return "OK"
}
