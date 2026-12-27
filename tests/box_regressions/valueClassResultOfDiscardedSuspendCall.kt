// A suspend call whose value class result is dropped as a statement: kotlinc casts the unboxed
// carrier (or its null) to the carrier's type before it drops it, for a nullable and a non-null
// result, and for a carrier that is a reference type.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Names(val list: List<String>)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Counts(val n: IntArray)

interface Source {
    suspend fun find(key: String): Name?
    suspend fun name(key: String): Name
    suspend fun names(key: String): Names?
    suspend fun counts(key: String): Counts
}

class Memory : Source {
    override suspend fun find(key: String): Name? = if (key == "none") null else Name(key)
    override suspend fun name(key: String): Name = Name(key)
    override suspend fun names(key: String): Names? = if (key == "none") null else Names(listOf(key))
    override suspend fun counts(key: String): Counts {
        pause()
        return Counts(intArrayOf(key.length))
    }
}

suspend fun pause(): Unit = suspendCoroutine { resumeLater = it }

var resumeLater: Continuation<Unit>? = null

fun builder(c: suspend () -> Unit) {
    c.startCoroutine(object : Continuation<Unit> {
        override val context: CoroutineContext = EmptyCoroutineContext
        override fun resumeWith(r: Result<Unit>) {
            r.getOrThrow()
        }
    })
}

fun box(): String {
    var ran = false
    builder {
        val source = Memory()
        source.find("a")
        source.find("none")
        source.name("b")
        source.names("c")
        source.names("none")
        source.find("d")
        source.counts("e")
        ran = true
    }
    resumeLater?.resume(Unit)
    return if (ran) "OK" else "FAIL"
}
