// A library body that reaches a class private to its file through an inline library function, and
// a member of that class that calls a top-level library function, on every lane (on Native and
// Wasm the bodies are lowered from the library's KLIB).
// MODULE: lib
fun decorate(text: String): String = "<$text>"

private open class Mid(private val tag: String) {
    fun describe(): String = decorate(tag)
}

private class Leaf : Mid("leaf")

@PublishedApi
internal fun describeLeaf(): String = Leaf().describe()

inline fun describeThroughInline(): String = describeLeaf()

// MODULE: main(lib)
fun box(): String {
    val described = describeThroughInline()
    return if (described == "<leaf>") "OK" else described
}
