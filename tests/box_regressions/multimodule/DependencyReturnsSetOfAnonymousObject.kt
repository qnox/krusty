// A library member returns `setOf(object : Map.Entry<String, List<String>> { ... })` as a
// `Set<Map.Entry<String, List<String>>>` (ktor's `StringValuesSingleImpl.entries`): kotlinc types the
// call `Set<anonymous>` and the return converts it by covariance. On Native and Wasm the body is
// lowered from the library's KLIB.
// MODULE: lib
interface Named {
    fun entries(): Set<Map.Entry<String, List<String>>>
}

class Single(private val name: String, private val values: List<String>) : Named {
    override fun entries(): Set<Map.Entry<String, List<String>>> = setOf(
        object : Map.Entry<String, List<String>> {
            override val key: String = name
            override val value: List<String> = values
        },
    )
}

// MODULE: main(lib)
fun box(): String {
    val entry = Single("a", listOf("b", "c")).entries().single()
    return if (entry.key == "a" && entry.value == listOf("b", "c")) "OK" else "${entry.key} ${entry.value}"
}
