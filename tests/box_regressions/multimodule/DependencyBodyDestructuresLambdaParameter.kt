// A dependency body whose lambda destructures its parameter (`{ (key, value) -> … }`) declares a
// local for each named component, on every lane: on Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
fun render(entries: List<Pair<String, Int>>): String {
    val parts = ArrayList<String>()
    entries.forEach { (key, value) -> parts.add("$key=$value") }
    return parts.joinToString(",")
}

// MODULE: main(lib)
fun box(): String {
    val rendered = render(listOf("a" to 1, "b" to 2))
    return if (rendered == "a=1,b=2") "OK" else rendered
}
