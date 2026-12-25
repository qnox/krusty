// A library member reads `name` of a bound function reference (ktor's
// `StackWalkingFailedFrame.getStackTraceElement` passes `StackWalkingFailed::failedToCaptureStackFrame.name`).
// On Native and Wasm the body is lowered from the library's KLIB, where the read is a call through the
// property accessor of `KFunction0`.
// MODULE: lib
object Failed {
    fun failedToCaptureStackFrame() {}
}

class Frame {
    fun element(): String = Failed::failedToCaptureStackFrame.name
}

// MODULE: main(lib)
fun box(): String {
    val name = Frame().element()
    return if (name == "failedToCaptureStackFrame") "OK" else name
}
