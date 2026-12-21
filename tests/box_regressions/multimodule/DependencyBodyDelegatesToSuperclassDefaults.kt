// A library class private to its file delegates to the constructor of another such class and
// leaves parameters to their defaults, on every lane (on Native and Wasm the bodies are lowered
// from the library's KLIB).
// MODULE: lib
private open class Reader(val source: String, val separator: String? = null, val limit: Int = 3) {
    fun describe(): String = "$source/${separator ?: "none"}/$limit"
}

private class MapReader(source: String) : Reader(source)

private class LimitedReader(source: String) : Reader(source, "|")

fun describeReaders(): String = MapReader("a").describe() + " " + LimitedReader("b").describe()

// MODULE: main(lib)
fun box(): String {
    val described = describeReaders()
    return if (described == "a/none/3 b/|/3") "OK" else described
}
