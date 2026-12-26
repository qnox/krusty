// A library constructor delegates to its class's private primary constructor with named arguments
// whose evaluation the compiler orders through temporaries, on every lane (on Native and Wasm the
// library's bodies are lowered from its KLIB).
// MODULE: lib
class Missing private constructor(message: String?, cause: Throwable?, val fields: List<String>) :
    RuntimeException(message, cause) {
    constructor(fields: List<String>, name: String) : this(
        message = if (fields.size == 1) "Field '${fields[0]}' of $name" else "Fields $fields of $name",
        cause = null,
        fields = fields,
    )
}

fun failWith(vararg fields: String): Nothing = throw Missing(fields.toList(), "Type")

// MODULE: main(lib)
fun box(): String {
    try {
        failWith("a", "b")
    } catch (e: Missing) {
        if (e.message != "Fields [a, b] of Type") return "message: ${e.message}"
        if (e.fields != listOf("a", "b")) return "fields: ${e.fields}"
    }
    val single = Missing(listOf("x"), "Other")
    return if (single.message == "Field 'x' of Other") "OK" else "single: ${single.message}"
}
