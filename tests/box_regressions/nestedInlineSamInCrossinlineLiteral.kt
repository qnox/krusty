var log = ""

fun work() {
    log += "w"
}

fun interface Job {
    fun run()
}

interface Task {
    fun go()
}

inline fun runLater(crossinline block: () -> Unit): Task = object : Task {
    override fun go() {
        block()
    }
}

fun box(): String {
    runLater { Job { work() }.run() }.go()
    return if (log == "w") "OK" else "fail: $log"
}
