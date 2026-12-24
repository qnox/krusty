// A dependency constructor's property initializer is an object literal whose member reads a
// library object (`StackWalkingFailedFrame` in ktor's `SuspendFunctionGun.continuation`): on Native
// and Wasm the constructor is lowered from the library's KLIB.
// The same literal's other member reads a library enum entry, whose class the constructor's
// initialization walk reaches through the literal too.
// MODULE: lib
enum class Mode { Idle, Busy }

interface Frame {
    val label: String
    val mode: String
}

object Failed : Frame {
    override val label: String get() = "failed"
    override val mode: String get() = Mode.Idle.name
}

class Gun(private val frames: Array<Frame?>) {
    val current: Frame = object : Frame {
        override val label: String get() = peek().label
        override val mode: String get() = Mode.Busy.name

        private fun peek(): Frame = frames.firstOrNull() ?: Failed
    }
}

// MODULE: main(lib)
fun box(): String {
    val current = Gun(arrayOf(null)).current
    val label = current.label
    if (label != "failed") return label
    return if (current.mode == "Busy") "OK" else current.mode
}
