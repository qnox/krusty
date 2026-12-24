// A dependency body whose Elvis has a non-null fallback, returned from a function whose result is
// nullable, lowers on every lane: on Native and Wasm the body is lowered from the library's KLIB,
// where the non-null conditional sits inside a block the nullable result type makes nullable.
// MODULE: lib
class Endpoint(val name: String?) {
    fun connect(fallback: String): String? {
        return name ?: fallback
    }
}

fun <T : Any> orElse(value: T?, fallback: T): T? {
    return value ?: fallback
}

// MODULE: main(lib)
fun box(): String {
    val named = Endpoint("a").connect("b")
    if (named != "a") return "named: $named"
    val anonymous = Endpoint(null).connect("b")
    if (anonymous != "b") return "anonymous: $anonymous"
    if (orElse<String>(null, "c") != "c") return "generic fallback"
    if (orElse("d", "c") != "d") return "generic value"
    return "OK"
}
