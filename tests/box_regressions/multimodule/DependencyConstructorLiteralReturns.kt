// A dependency constructor's property initializer is an object literal whose members return early
// (ktor's `SuspendFunctionGun.continuation`: `resumeWith` returns out of an inline `onFailure`
// lambda, and a getter returns from inside a loop): on Native and Wasm the constructor is lowered
// from the library's KLIB.
// MODULE: lib
interface Sink {
    val name: String
    fun accept(value: Result<Int>)
}

class Gun(private val seen: MutableList<String>, private val steps: Array<String?>) {
    val sink: Sink = object : Sink {
        override val name: String
            get() {
                val first = seen.firstOrNull()
                if (first != null) return first
                var index = steps.size - 1
                while (index >= 0) {
                    val step = steps[index--]
                    if (step != "skip") {
                        if (step != null) return step
                    }
                }
                error("Not started")
            }

        override fun accept(value: Result<Int>) {
            value.onFailure {
                seen.add("failed")
                return
            }
            seen.add("ok")
        }
    }
}

// MODULE: main(lib)
fun box(): String {
    val seen = mutableListOf<String>()
    val sink = Gun(seen, arrayOf("skip", "empty")).sink
    if (sink.name != "empty") return sink.name
    sink.accept(Result.failure(IllegalStateException()))
    sink.accept(Result.success(1))
    return if (sink.name == "failed" && seen.size == 2) "OK" else "${sink.name} $seen"
}
