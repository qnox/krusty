import kotlin.coroutines.*

class Wrap(val m: Map<String, Int>)

class Api {
    val servers = mutableMapOf<String, Wrap>()
    var last = ""

    // A terminal safe call whose selector never suspends joins its arms ahead of one return, and the
    // constructor argument built in the selector stays ahead of `new`.
    suspend fun start(id: String) {
        servers[id]?.let { server ->
            val updated = Wrap(server.m.toMutableMap().apply { put("state", 1) })
            servers[id] = updated
        }
    }

    suspend fun assign(id: String?) {
        id?.let { last = it }
    }

    suspend fun store(id: String?) {
        id?.let { servers[it] = Wrap(mapOf(it to 1)) }
    }
}

private fun <T> runSuspend(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val api = Api()
    runSuspend {
        api.start("missing")
        api.servers["a"] = Wrap(mapOf("k" to 0))
        api.start("a")
        api.assign(null)
        api.assign("x")
        api.store(null)
        api.store("b")
    }
    if (api.servers["a"]?.m != mapOf("k" to 0, "state" to 1)) return "Fail start: ${api.servers["a"]?.m}"
    if (api.last != "x") return "Fail assign: ${api.last}"
    if (api.servers["b"]?.m != mapOf("b" to 1)) return "Fail store"
    if (api.servers.containsKey("missing")) return "Fail missing"
    return "OK"
}
