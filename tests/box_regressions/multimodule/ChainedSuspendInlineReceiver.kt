// MODULE: lib
// FILE: Library.kt
package fixtures

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

class Reply(val value: String) {
    suspend fun unwrap(): Any? = suspendCoroutineUninterceptedOrReturn { value }
}

class Http {
    suspend fun request(url: String): Reply = suspendCoroutineUninterceptedOrReturn { Reply(url) }
}

suspend inline fun Http.get(url: String): Reply = request(url)

suspend inline fun <reified T> Reply.body(): T = unwrap() as T

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Client(private val http: Http, private val base: String) {
    suspend fun chained(): String {
        val url = "$base/app"
        return http.get(url).body()
    }

    suspend fun named(): String {
        val url = "$base/app"
        val response = http.get(url)
        return response.body()
    }

    suspend fun input(response: Reply): String = response.body()
}

fun <T> await(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val client = Client(Http(), "base")
    val chained = await { client.chained() }
    if (chained != "base/app") return "fail chained: $chained"
    val named = await { client.named() }
    if (named != "base/app") return "fail named: $named"
    val input = await { client.input(Reply("direct")) }
    if (input != "direct") return "fail input: $input"
    return "OK"
}
