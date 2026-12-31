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

fun <V> transformed(sink: Sink<V>, value: V, back: (V) -> V): String =
    sink.put(value?.let(back))

fun box(): String {
    val got = generic(Member(), "x") + safeCall(Member(), "x") + present(Member(), "x") +
        transformed(Member(), "x") { it }
    return if (got == "extension extension member extension ") "OK" else "fail: $got"
}
