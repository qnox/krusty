var log = ""

fun work() {
    log += "w"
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
    runLater { Runnable { work() }.run() }.go()
    return if (log == "w") "OK" else "fail: $log"
}
