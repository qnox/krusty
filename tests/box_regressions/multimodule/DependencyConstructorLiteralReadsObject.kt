// A dependency constructor's property initializer is an object literal whose member reads a
// library object (`StackWalkingFailedFrame` in ktor's `SuspendFunctionGun.continuation`): on Native
// and Wasm the constructor is lowered from the library's KLIB.
// MODULE: lib
interface Frame {
    val label: String
}

object Failed : Frame {
    override val label: String get() = "failed"
}

class Gun(private val frames: Array<Frame?>) {
    val current: Frame = object : Frame {
        override val label: String get() = peek().label

        private fun peek(): Frame = frames.firstOrNull() ?: Failed
    }
}

// MODULE: main(lib)
fun box(): String {
    val label = Gun(arrayOf(null)).current.label
    return if (label == "failed") "OK" else label
}
