// WITH_STDLIB
enum class Mode { START, STOP }

class Result {
    data class Saved(val value: String)
}

class Driver {
    class Local

    fun run(mode: Mode): Result.Saved {
        val value = when (mode) {
            Mode.START -> "OK"
            Mode.STOP -> "FAIL"
        }
        return Result.Saved(value)
    }
}

fun box(): String = Driver().run(Mode.START).value
