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

    val outer = Wrapped("outer", caught)
    outer.addSuppressed(IllegalArgumentException("late"))
    val report = outer.stackTraceToString()
    val lines = report.lines()
    if (lines.first() != "Wrapped: outer") return "outer header: " + report
    val causedBy = lines.indexOf("Caused by: " + caught.toString())
    if (causedBy < 0) return "no cause section: " + report
    if (lines.none { it.trim() == "Suppressed: java.lang.IllegalArgumentException: late" || it.trim() == "Suppressed: kotlin.IllegalArgumentException: late" }) {
        return "no suppressed section: " + report
    }
    outer.printStackTrace()
    return "OK"
}
