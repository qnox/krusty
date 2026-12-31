typealias Handler = (cause: Throwable?) -> Unit
typealias Mapper<T> = (T) -> String

interface Task {
    fun run()
}

class Recorder : Task, Handler {
    val events = StringBuilder()

    override fun run() {
        events.append("run;")
    }

    override fun invoke(cause: Throwable?) {
        events.append(if (cause == null) "ok;" else "failed:${cause.message};")
    }
}

class Describer : Mapper<Int> {
    override fun invoke(value: Int): String = "#$value"
}

typealias Supplier = () -> Int

class Tail : Handler, Base() {
    override fun invoke(cause: Throwable?) {
        events.append("tail;")
    }
}

open class Base {
    val events = StringBuilder()
}

enum class Counter : Supplier {
    First { override fun invoke() = 1 },
    Second;

    override fun invoke() = 2
}

fun box(): String {
    val tail = Tail()
    tail(null)
    if (tail.events.toString() != "tail;") return "FAIL: ${tail.events}"
    if (Counter.First() != 1 || Counter.Second() != 2) return "FAIL: enum"

    val recorder = Recorder()
    recorder.run()
    recorder(null)
    (recorder as Handler)(IllegalStateException("x"))
    if (recorder.events.toString() != "run;ok;failed:x;") return "FAIL: ${recorder.events}"
    val describer: Mapper<Int> = Describer()
    return if (describer(7) == "#7") "OK" else "FAIL: ${describer(7)}"
}
