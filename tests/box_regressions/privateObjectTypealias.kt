// WITH_STDLIB
object Proxy {
    private typealias Endpoint = Pair<String, ByteArray?>
    private val endpoint: Endpoint by lazy { "a" to null }
    fun resolve(): Endpoint = endpoint
    fun post(endpoint: Endpoint) = endpoint
}

fun box(): String {
    val resolved = Proxy.resolve()
    val posted = Proxy.post(resolved)
    return if (posted == resolved && posted.first == "a" && posted.second == null) "OK" else "fail"
}
