// LANGUAGE: +ContextParameters +CallableReferencesToContextual

// MODULE: lib
// FILE: Library.kt
package library

class ExternalFormatter(private val suffix: String) {
    context(prefix: String)
    fun format(value: String): String = prefix + value + suffix
}

// MODULE: main(lib)
// FILE: main.kt
import library.ExternalFormatter

class LocalFormatter(private val suffix: String) {
    context(prefix: String)
    fun format(value: String): String = prefix + value + suffix
}

fun box(): String {
    context("O") {
        val local = LocalFormatter::format
        if (local(LocalFormatter("K"), "!") != "O!K") return "local captured operands"
        val external = ExternalFormatter::format
        if (external(ExternalFormatter("K"), "!") != "O!K") return "external captured operands"
    }
    return "OK"
}
