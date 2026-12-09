// WITH_STDLIB
class Failure {
    fun reject(): Nothing = error("invalid: ${this::class.simpleName}")
}
fun box(): String {
    try {
        Failure().reject()
    } catch (problem: IllegalStateException) {
        if (problem.message == "invalid: Failure") return "OK"
        return problem.message ?: "missing message"
    }
}
