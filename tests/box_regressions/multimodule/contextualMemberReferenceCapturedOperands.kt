// TARGET_BACKEND: JVM_IR
// KOTLINC_VERSION: [2.5.0,)
// Kotlin 2.4 fails during JVM IR lowering of contextual member references.
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
// WITH_REFLECT
// PLATFORM-SPECIFIC: inspects the bound callable's Java method and its JVM return class.

// MODULE: lib
// FILE: Library.kt
package library

class ExternalFormatter(private val suffix: String) {
    context(prefix: String, separator: Char)
    fun format(value: String = ""): String = prefix + separator + value + suffix
}

// MODULE: main(lib)
// FILE: main.kt
import kotlin.reflect.jvm.javaMethod
import library.ExternalFormatter

class LocalFormatter(private val suffix: String) {
    context(prefix: String, separator: Char)
    fun format(value: String = ""): String = prefix + separator + value + suffix
}

fun box(): String {
    context("O", '-') {
        val local = LocalFormatter("K")::format
        if (local.returnType.toString() != "kotlin.String") return "local Kotlin return type"
        if (local.javaMethod?.returnType != String::class.java) return "local JVM return type"
        if (local("!") != "O-!K") return "local captured operands"

        val external = ExternalFormatter("K")::format
        if (external.returnType.toString() != "kotlin.String") return "external Kotlin return type"
        if (external.javaMethod?.returnType != String::class.java) return "external JVM return type"
        if (external("!") != "O-!K") return "external captured operands"
    }
    return "OK"
}
