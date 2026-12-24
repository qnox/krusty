// A library function calls a generic member that a file-private class inherits from a public
// class, as kotlinx.coroutines `launch` calls `AbstractCoroutine.start` through its private
// `StandaloneCoroutine`. The private class's fake override has no provider declaration of its
// own, so the call resolves to the public member it was inherited from.
// MODULE: lib
abstract class Base<T>(parentContext: String) {
    val context: String = parentContext
    var log = ""
    protected open fun onStart() { log += "base-start;" }
    protected open fun handleJobException(exception: Throwable): Boolean = false
    fun <R> start(mode: Int, receiver: R, block: (R) -> T) {
        log += "mode$mode;"
        onStart()
        block(receiver)
    }
    fun fail(e: Throwable): Boolean = handleJobException(e)
}

val reports = ArrayList<String>()

private open class Standalone(parentContext: String) : Base<Unit>(parentContext) {
    override fun handleJobException(exception: Throwable): Boolean {
        reports.add("$context ${exception.message}")
        return true
    }
}

private class Lazy(parentContext: String, private val block: () -> String) : Standalone(parentContext) {
    override fun onStart() { log += "lazy-start:" + block() + ";" }
}

fun launch(parent: String, lazy: Boolean, block: () -> String): Base<Unit> {
    val coroutine = if (lazy) Lazy(parent, block) else Standalone(parent)
    coroutine.start(1, coroutine) { it.log += "blk;" }
    return coroutine
}

// MODULE: main(lib)
fun box(): String {
    val plain = launch("p", false) { "x" }
    if (plain.log != "mode1;base-start;blk;") return "fail: plain ${plain.log}"
    if (!plain.fail(RuntimeException("boom"))) return "fail: plain handler"
    val lazy = launch("q", true) { "y" }
    if (lazy.log != "mode1;lazy-start:y;blk;") return "fail: lazy ${lazy.log}"
    if (!lazy.fail(RuntimeException("bang"))) return "fail: lazy handler"
    if (reports.toString() != "[p boom, q bang]") return "fail: reports $reports"
    return "OK"
}
