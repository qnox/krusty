// WITH_STDLIB
// A suspend lambda is a class of its own, so it reaches a private member-extension property of the
// enclosing class through that class's access bridge, for a read and for a write.
import kotlin.coroutines.*

suspend fun run1(block: suspend () -> String): String = block()

class Holder {
    private var written = ""
    private val Int.shown: String get() = "f$this"
    private var String.stored: String
        get() = written + this
        set(value) {
            written = value + this
        }

    fun inAnObject(): String = object { fun go() = 1.shown }.go()

    suspend fun read(): String = run1 { 2.shown }

    suspend fun write(): String = run1 {
        "w".stored = "v"
        "r".stored
    }
}

fun box(): String {
    var result = ""
    suspend {
        val holder = Holder()
        result = holder.inAnObject() + holder.read() + holder.write()
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "f1f2vwr") "OK" else result
}
