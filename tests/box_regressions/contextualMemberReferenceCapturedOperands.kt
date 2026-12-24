// TARGET_BACKEND: JVM_IR
// KOTLINC_VERSION: [2.5.0,)
// The Kotlin 2.4 JVM oracle fails during contextual callable-reference lowering.
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
// WITH_REFLECT
// PLATFORM-SPECIFIC: inspects the bound callable's Java method and its JVM return class.

import kotlin.reflect.jvm.javaMethod

class ContextReceiver(private val suffix: String) {
    context(prefix: String, separator: Char)
    fun format(value: String = ""): String = prefix + separator + value + suffix
}

fun box(): String {
    context("O", '-') {
        val reference = ContextReceiver("K")::format
        if (reference.returnType.toString() != "kotlin.String") return "Kotlin return type"
        if (reference.javaMethod?.returnType != String::class.java) return "JVM return type"
        if (reference("!") != "O-!K") return "captured operands"
    }
    return "OK"
}
