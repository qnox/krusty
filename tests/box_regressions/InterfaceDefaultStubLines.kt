// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

interface Backend {
    val id: String

    suspend fun create(
        name: String,
        timeout: Long = 5,
        retries: Int = 3,
    ): String {
        return "$id:$name:$timeout:$retries"
    }

    fun plain(
        name: String,
        n: Int = 1,
    ): String = name + n

    fun block(
        name: String,
        n: Int = 2,
    ): String {
        return name + n
    }
}

class Impl : Backend {
    override val id: String = "impl"
}

fun box(): String {
    val b: Backend = Impl()
    if (b.plain("a") != "a1") return "Fail plain: ${b.plain("a")}"
    if (b.block("b") != "b2") return "Fail block: ${b.block("b")}"
    var result: String? = null
    val completion = object : Continuation<String> {
        override val context: CoroutineContext = EmptyCoroutineContext
        override fun resumeWith(value: Result<String>) {
            result = value.getOrThrow()
        }
    }
    val body: suspend () -> String = { b.create("c") }
    val started = body.startCoroutineUninterceptedOrReturn(completion)
    val answer = if (started === COROUTINE_SUSPENDED) result else started
    return if (answer == "impl:c:5:3") "OK" else "Fail create: $answer"
}
