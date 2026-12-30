// MODULE: lib
// FILE: Library.kt
package fixtures

fun describe(value: Any): String = value.toString()

// A private member is declared and called by the library's own IR alone, so the library's
// executable IR holds it without any other module naming it.
class Channel {
    private fun held(): String = "held"
    fun run(): String = held()
}

inline fun <reified T> describeIf(value: Any): String = if (value is T) describe(value) else "other"

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    if (describeIf<String>("a") != "a") return "Fail match"
    if (describeIf<Int>("a") != "other") return "Fail mismatch"
    if (Channel().run() != "held") return "Fail private member"
    return "OK"
}
