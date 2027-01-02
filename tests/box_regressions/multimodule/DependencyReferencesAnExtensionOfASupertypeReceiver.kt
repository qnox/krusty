// MODULE: lib
// FILE: lib.kt
package fixtures

fun textOrNull(builder: StringBuilder): String? = builder.takeIf(StringBuilder::isNotEmpty)?.toString()

// MODULE: main(lib)
// FILE: main.kt
import fixtures.textOrNull

fun box(): String {
    val filled = textOrNull(StringBuilder("text"))
    val empty = textOrNull(StringBuilder())
    return if (filled == "text" && empty == null) "OK" else "$filled/$empty"
}
