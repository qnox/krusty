// WITH_STDLIB
object Proxy {
    private typealias Endpoint = Pair<String, ByteArray?>
    private val endpoint: Endpoint by lazy { "a" to null }
    fun resolve(): Endpoint = endpoint
    fun post(endpoint: Endpoint) = endpoint
    fun current() = endpoint
    fun choose(useResolved: Boolean, plain: Pair<String, ByteArray?>) =
        if (useResolved) {
            val value = resolve()
            value
        } else {
            plain
        }
}

fun currentEndpoint() = Proxy.resolve()

fun box(): String {
    val resolved = currentEndpoint()
    val posted = Proxy.post(resolved)
    if (posted != resolved || posted.first != "a" || posted.second != null) return "post"
    if (Proxy.current() != resolved || Proxy.choose(true, "b" to null) != resolved) return "alias"
    if (Proxy.choose(false, "b" to null).first != "b") return "fallback"
    return "OK"
}
