// A library's reified inline function assigns a property of a class the caller passes in, as
// Ktor's `setBody` assigns the request builder's `body`. Every lane runs it from krusty's own
// library; `klib_raw_inline_setter_e2e.rs` (Native) links it against a library serialized without
// a prepared copy, where the consumer expands the serialized body and its property setter.
// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

class Builder {
    var body: Any = "none"
    var kind: String? = null
}

inline fun <reified T> Builder.setBody(value: T) {
    when (value) {
        null -> {
            body = "null"
            kind = null
        }
        is String -> body = value
        else -> {
            body = value
            kind = T::class.simpleName
        }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.Builder
import fixture.setBody

fun box(): String {
    val builder = Builder()
    builder.setBody("text")
    if (builder.body != "text" || builder.kind != null) return "string: ${builder.body} ${builder.kind}"
    builder.setBody(42)
    if (builder.body != 42 || builder.kind != "Int") return "int: ${builder.body} ${builder.kind}"
    builder.setBody<String?>(null)
    if (builder.body != "null" || builder.kind != null) return "null: ${builder.body} ${builder.kind}"
    return "OK"
}
