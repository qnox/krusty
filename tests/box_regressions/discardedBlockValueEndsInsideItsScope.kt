class Hints(private val patterns: List<String>) {
    fun instanceHints(known: Set<String>): Set<String>? {
        val hints = mutableSetOf<String>()
        for (pattern in patterns) {
            val head = pattern.split("/").first()
            if (head == "**") return null
            if (head.any { it == '*' }) {
                val matched = known.filter { it.startsWith(head.substringBefore('*')) }
                if (matched.isEmpty()) continue
                hints.addAll(matched)
            } else if (head in known) {
                hints.add(head)
            }
        }
        return hints
    }
}

fun collect(into: MutableSet<String>, from: List<String>, flag: Boolean) {
    if (flag) {
        val taken = from.take(1)
        into.addAll(taken)
    } else if (from.size > 1) {
        into.add("more")
    }
    into.add("done")
}

fun box(): String {
    val hints = Hints(listOf("a*", "b", "c")).instanceHints(setOf("ab", "b", "ac"))
    if (hints != setOf("ab", "ac", "b")) return "Fail: $hints"
    if (Hints(listOf("**")).instanceHints(setOf("a")) != null) return "Fail: any"
    val taken = mutableSetOf<String>()
    collect(taken, listOf("x", "y"), true)
    collect(taken, listOf("p", "q"), false)
    return if (taken == setOf("x", "more", "done")) "OK" else "Fail: $taken"
}
