// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the checked result is a Java platform type (`java.util.Optional.get`), whose
// not-null check only exists on a target with Java interop.
// A platform value a suspension returns is checked through a temporary: kotlinc stores the result,
// marks the line in effect before the suspending call, then reads the temporary for the check and
// again as the value. The call and its receiver on one line leave nothing to mark, so that
// temporary folds into a `dup`. Both shapes below are byte-identical to kotlinc, which the
// continuation's `nl` debug metadata shows.
import java.util.Optional
import kotlin.coroutines.*

suspend fun <T> Optional<T>.awaitIt(): T = get()

class Client {
    fun fetch(value: String): Optional<String> = Optional.of(value)
}

suspend fun chained(client: Client, value: String): Int {
    val response: String =
        client
            .fetch(value)
            .awaitIt()
    return response.length
}

suspend fun sameLine(client: Client, value: String): Int {
    val response: String = client.fetch(value).awaitIt()
    return response.length
}

var result = "fail"

fun builder(c: suspend () -> String) {
    c.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
}

fun box(): String {
    builder {
        val client = Client()
        "${chained(client, "abc")}${sameLine(client, "de")}"
    }
    return if (result == "32") "OK" else result
}
