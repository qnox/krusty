class Wrapped(message: String, cause: Throwable?) : RuntimeException(message, cause)

fun thrower(depth: Int): Nothing {
    if (depth == 0) throw IllegalStateException("bottom")
    thrower(depth - 1)
}

fun box(): String {
    val caught = try {
        thrower(3)
    } catch (e: IllegalStateException) {
        e
    }
    val plain = caught.stackTraceToString()
    if (plain.lines().first() != caught.toString()) return "header: " + plain
    if (plain != caught.stackTraceToString()) return "unstable report"

    val late = IllegalArgumentException("late")
    val outer = Wrapped("outer", caught)
    outer.addSuppressed(late)
    val report = outer.stackTraceToString()
    val lines = report.lines()
    if (lines.first() != "Wrapped: outer") return "outer header: " + report
    if (lines.indexOf("Caused by: " + caught.toString()) < 0) return "no cause section: " + report
    if (lines.none { it.trim() == "Suppressed: " + late.toString() }) return "no suppressed section: " + report
    outer.printStackTrace()
    return "OK"
}
