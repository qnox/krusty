
enum class Mode {
    READY,
    OTHER
}

class Holder {
    companion object {
        val READY: Mode = Mode.OTHER
    }
}

fun box(): String = if (Holder.READY == Mode.OTHER) "OK" else "FAIL"
