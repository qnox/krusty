// WITH_STDLIB
import kotlin.coroutines.*

fun run(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

interface Action {
    fun run()
}

class Response {
    private var stored: String = ""
    var content: String
        get() = stored
        private set(value) {
            stored = value
        }

    var status: String = ""
        private set(value) {
            field = value
        }

    fun launch(source: String) {
        run { content = source }
    }

    fun report(source: String) {
        object : Action {
            override fun run() {
                status = source
            }
        }.run()
    }

    companion object {
        private var shared: String = ""
        var last: String
            get() = shared
            private set(value) {
                shared = value
            }
    }

    fun remember(source: String) {
        object : Action {
            override fun run() {
                last = source
            }
        }.run()
    }
}

fun box(): String {
    val response = Response()
    response.launch("O")
    response.report("K")
    response.remember("!")
    val result = response.content + response.status + Response.last
    return if (result == "OK!") "OK" else result
}
