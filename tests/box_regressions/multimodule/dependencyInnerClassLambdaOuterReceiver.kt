// MODULE: library
// FILE: Library.kt
package fixture

class Sink {
    var log = ""
}

interface Continuation {
    fun Loop.resumeOn(value: String)
}

class Recorder(private val sink: Sink) : Continuation {
    override fun Loop.resumeOn(value: String) {
        sink.log += name() + value
    }
}

open class Loop(private val tag: String) {
    fun name(): String = tag

    private inner class Task(private val continuation: Continuation) {
        fun run() {
            with(continuation) { resumeOn("!") }
        }

        fun deferred(): () -> String = { name() + "?" }
    }

    fun start(continuation: Continuation): String {
        val task = Task(continuation)
        task.run()
        return task.deferred()()
    }
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val sink = Sink()
    val deferred = Loop("L").start(Recorder(sink))
    return if (sink.log == "L!" && deferred == "L?") "OK" else "fail: ${sink.log} $deferred"
}
