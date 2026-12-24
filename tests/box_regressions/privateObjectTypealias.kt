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

typealias Text<T> = String
fun <T> text(): Text<T> = "OK"
fun inferredText() = text<Int>()
fun inferredBlockText(preferAlias: Boolean) = if (preferAlias) {
    val value = text<Int>()
    value
} else {
    "fallback"
}
fun <U> inferredFormalText() = text<U>()

fun <T> textOf(value: T): Text<T> = value.toString()
fun <U> inferredArgumentText(value: U) = textOf(value)

open class TextStore<T>(private val value: T) {
    fun get(): Text<T> = value.toString()
}

fun inferredMemberText(store: TextStore<Int>) = store.get()

class NumberTextStore(value: Int) : TextStore<Int>(value)

fun inferredInheritedMemberText(store: NumberTextStore) = store.get()

fun box(): String {
    val resolved = currentEndpoint()
    val posted = Proxy.post(resolved)
    if (posted != resolved || posted.first != "a" || posted.second != null) return "post"
    if (Proxy.current() != resolved || Proxy.choose(true, "b" to null) != resolved) return "alias"
    if (Proxy.choose(false, "b" to null).first != "b") return "fallback"
    if (inferredText() != "OK" || inferredFormalText<String>() != "OK") return "type argument"
    if (inferredBlockText(true) != "OK" || inferredBlockText(false) != "fallback") return "block"
    if (inferredArgumentText(3) != "3" || inferredMemberText(TextStore(7)) != "7") return "inference"
    if (inferredInheritedMemberText(NumberTextStore(8)) != "8") return "inherited inference"
    return "OK"
}
