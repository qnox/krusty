// WITH_STDLIB
// A member whose parameter cannot take a nullable argument is inapplicable, so the extension that
// widens the type parameter is selected, however the nullable argument is written.

interface Sink<V> {
    fun put(value: V): String
}

fun <V> Sink<V>.put(value: V?): String = "extension "

fun <W> maybe(value: W): W? = value

fun <T> T.same(): T = this

class Member : Sink<String> {
    override fun put(value: String): String = "member "
}

fun <V> generic(sink: Sink<V>, value: V): String = sink.put(maybe(value))

fun <V> safeCall(sink: Sink<V>, value: V): String = sink.put(value?.same())

fun <V> present(sink: Sink<V>, value: V): String = sink.put(value.same())

fun <K, V> drop(map: MutableMap<K, V>, key: K, value: V, back: (V) -> V): Boolean =
    map.remove(key, value?.let(back))

fun box(): String {
    val map = mutableMapOf("a" to 1, "b" to 2)
    val got = generic(Member(), "x") + safeCall(Member(), "x") + present(Member(), "x") +
        drop(map, "a", 1) { it } + map.keys
    return if (got == "extension extension member true[b]") "OK" else "fail: $got"
}
