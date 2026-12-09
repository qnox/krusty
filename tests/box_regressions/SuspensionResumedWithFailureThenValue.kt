// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var pending: Continuation<String>? = null

suspend fun park(): String = suspendCoroutine { pending = it }

suspend fun twice(): String {
    val first = try {
        park()
    } catch (e: IllegalStateException) {
        "caught:" + e.message
    }
    val second = park()
    return first + "/" + second
}

fun box(): String {
    var result: String? = null
    val completion = object : Continuation<String> {
        override val context: CoroutineContext = EmptyCoroutineContext
        override fun resumeWith(value: Result<String>) {
            result = value.getOrThrow()
        }
    }
    val body: suspend () -> String = { twice() }
    body.startCoroutine(completion)
    pending!!.resumeWithException(IllegalStateException("boom"))
    pending!!.resume("second")
    return if (result == "caught:boom/second") "OK" else "Fail: $result"
}
