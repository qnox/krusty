// A dependency body that discards a safe call returning `Unit` (`listener?.notify(...)`) lowers
// it as a safe call whose absent receiver answers `Unit`, on every lane: on Native and Wasm the
// body is lowered from the library's KLIB.
// MODULE: lib
class Listener {
    var calls = 0
    fun notify(count: Int) {
        calls += count
    }
}

fun notifyTwice(listener: Listener?) {
    listener?.notify(1)
    listener?.notify(2)
}

// MODULE: main(lib)
fun box(): String {
    val listener = Listener()
    notifyTwice(listener)
    if (listener.calls != 3) return "calls: ${listener.calls}"
    notifyTwice(null)
    return "OK"
}
