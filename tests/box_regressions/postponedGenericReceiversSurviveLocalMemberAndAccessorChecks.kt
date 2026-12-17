
class CaptureToken(val text: String)
class CaptureSink<T> {
    var count: Int = 0
    fun remember(value: T): Boolean { count++; return true }
}
fun <T> collectCaptured(block: CaptureSink<T>.() -> Unit): CaptureSink<T> {
    val sink = CaptureSink<T>()
    sink.block()
    return sink
}
fun anonymousMethod() {
    collectCaptured { object { fun probe() = remember(CaptureToken("OK")) } }
}
fun localMethod() {
    collectCaptured { class Local { fun probe() = remember(CaptureToken("OK")) } }
}
fun anonymousSetter() {
    collectCaptured {
        object {
            var value: CaptureToken
                get() = CaptureToken("OK")
                set(value) { remember(value) }
        }
    }
}
fun localSetter() {
    collectCaptured {
        class Local {
            var value: CaptureToken
                get() = CaptureToken("OK")
                set(value) { remember(value) }
        }
    }
}
class CaptureOuter(val text: String) {
    fun read(): String {
        var answer = "missing enclosing instance"
        val sink = collectCaptured {
            class Local {
                fun probe(): String {
                    remember(CaptureToken("seen"))
                    return this@CaptureOuter.text
                }
            }
            answer = Local().probe()
        }
        return if (sink.count == 1) answer else "missing receiver"
    }
}
fun box(): String {
    anonymousMethod()
    localMethod()
    anonymousSetter()
    localSetter()
    val sink = collectCaptured {
        class Used { fun probe() = remember(CaptureToken("OK")) }
        class Unused
        Used().probe()
        Unused()
    }
    return if (sink.count == 1) CaptureOuter("OK").read() else "missing receiver"
}
