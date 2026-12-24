// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
// MODULE: lib
// FILE: Library.kt
package library

class ExternalFormatter(private val suffix: String) {
    context(prefix: String, separator: Char)
    fun format(value: String): String = prefix + separator + value + suffix
}

// MODULE: main(lib)
// FILE: main.kt
import library.ExternalFormatter

fun box(): String {
    context("O", '-') {
        val external = ExternalFormatter("K")::format
        return if (external("!") == "O-!K") "OK" else "captured operands"
    }
}
