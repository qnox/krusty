typealias Handler = (cause: Throwable?) -> Unit
typealias Mapper<T> = (T) -> String

class Recorder : Runnable, Handler {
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

fun box(): String {
    val recorder = Recorder()
    recorder.run()
    recorder(null)
    (recorder as Handler)(IllegalStateException("x"))
    if (recorder.events.toString() != "run;ok;failed:x;") return "FAIL: ${recorder.events}"
    val describer: Mapper<Int> = Describer()
    return if (describer(7) == "#7") "OK" else "FAIL: ${describer(7)}"
}
