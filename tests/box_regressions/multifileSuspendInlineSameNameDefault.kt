// FILE: Builders.kt
import kotlin.coroutines.*

class Url(val path: String)

class HttpStatement(val url: String, val tag: String)

class HttpRequestBuilder {
    var url: Url? = null
    var tag: String = "default"
}

class HttpClient {
    suspend fun ping() {
        suspendCoroutine<Unit> { it.resume(Unit) }
    }

    suspend fun execute(builder: HttpRequestBuilder): HttpStatement {
        suspendCoroutine<Unit> { it.resume(Unit) }
        return HttpStatement(builder.url?.path ?: "", builder.tag)
    }
}

suspend inline fun HttpClient.prepareRequest(builder: HttpRequestBuilder): HttpStatement {
    ping()
    return execute(builder)
}

suspend inline fun HttpClient.prepareGet(builder: HttpRequestBuilder): HttpStatement =
    prepareRequest(builder)

suspend inline fun HttpClient.prepareGet(block: HttpRequestBuilder.() -> Unit): HttpStatement =
    prepareGet(HttpRequestBuilder().apply(block))

class Service {
    suspend fun step(value: String): String = suspendCoroutine { it.resume(value) }

    suspend inline fun fetch(block: () -> String): String {
        val prefix = step("svc:")
        return prefix + block()
    }
}

// FILE: BuildersWithUrl.kt
import kotlin.coroutines.*

suspend inline fun HttpClient.prepareGet(
    url: Url,
    block: HttpRequestBuilder.() -> Unit = {},
): HttpStatement = prepareGet {
    this.url = url
    block()
}

fun box(): String {
    var result = ""
    suspend {
        val client = HttpClient()
        val first = client.prepareGet(Url("/one"))
        val second = client.prepareGet(Url("/two")) { tag = "custom" }
        val third = Service().fetch { "ok" }
        "${first.url}:${first.tag};${second.url}:${second.tag};$third"
    }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return if (result == "/one:default;/two:custom;svc:ok") "OK" else "fail: $result"
}
