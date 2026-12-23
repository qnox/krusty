// A library member tests whether a `lateinit` property of its class is assigned, directly and
// inside an inlined lambda, through `::property.isInitialized`. The reference designates the
// property's field and is never evaluated, as in kotlinc.
// MODULE: lib
class Trace {
    private lateinit var result: String

    fun record(value: String) {
        result = value
    }

    fun ready(): Boolean = ::result.isInitialized

    fun text(): String = buildString {
        if (!::result.isInitialized) {
            append("none")
            return@buildString
        }
        append(result)
    }
}

// MODULE: main(lib)
fun box(): String {
    val trace = Trace()
    if (trace.ready()) return "fail: ready before record"
    if (trace.text() != "none") return "fail: before ${trace.text()}"
    trace.record("done")
    if (!trace.ready()) return "fail: not ready after record"
    if (trace.text() != "done") return "fail: after ${trace.text()}"
    return "OK"
}
