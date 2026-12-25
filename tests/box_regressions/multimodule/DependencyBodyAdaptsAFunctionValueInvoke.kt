// A dependency body that references a function value's `invoke` where the function type returns
// `Unit` is adapted by kotlinc: the closure binds the value to the adapter's extension receiver,
// ahead of the function type's parameters.
// MODULE: lib
class Recorder : (Int, Int) -> Any? {
    var last = 0
    override operator fun invoke(first: Int, second: Int): Any? {
        last = first * second
        return last
    }
}

fun adapted(recorder: Recorder): (Int, Int) -> Unit = recorder::invoke

// MODULE: main(lib)
fun box(): String {
    val recorder = Recorder()
    adapted(recorder)(6, 7)
    if (recorder.last != 42) return "FAIL ${recorder.last}"
    return "OK"
}
