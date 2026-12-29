import kotlin.coroutines.*

fun runIt(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

class Holder {
    private val userId = "u"
    private val other = "o"
    private var written = ""
    private val prefix get() = "p"
    private fun first(a: String): String = a
    private fun second(a: String): String = a
    private fun both(a: String, b: String): String = a + b
    private fun self(): Holder = this
    val log = StringBuilder()

    fun run() {
        runIt { log.append(second(first(userId))) }
        runIt { log.append(both(other, second("q"))) }
        runIt { log.append(self().prefix) }
        runIt { written = first(other) }
        runIt { log.append(written) }
    }
}

fun box(): String {
    val holder = Holder()
    holder.run()
    return if (holder.log.toString() == "uoqpo") "OK" else holder.log.toString()
}
