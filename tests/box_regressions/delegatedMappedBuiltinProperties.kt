// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: delegating `Map.Entry` forwards each Kotlin property through its JVM getter and a
// bridge method, a class shape that exists only on the JVM. Native and Wasm do not yet delegate a
// `Map.Entry` at all (Native crashes at run time, Wasm declines it); delegatedCharSequence.kt
// keeps the `CharSequence` half of this coverage on every target.

class Entry(private val entry: Map.Entry<String, Int>) : Map.Entry<String, Int> by entry

fun box(): String {
    val entry: Map.Entry<String, Int> = Entry(mapOf("k" to 3).entries.first())
    if (entry.key != "k" || entry.value != 3) return "Fail entry"
    return "OK"
}
