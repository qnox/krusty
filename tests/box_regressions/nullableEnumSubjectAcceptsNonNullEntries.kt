
enum class Phase {
    READY,
    WAITING
}

fun renderPhase(phase: Phase?): String {
    when (phase) {
        Phase.READY -> return "ready"
        Phase.WAITING -> return "waiting"
        null -> Unit
    }
    return "none"
}

fun box(): String =
    if (renderPhase(Phase.READY) == "ready" && renderPhase(null) == "none") "OK" else "FAIL"
