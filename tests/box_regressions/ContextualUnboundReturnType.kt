// TARGET_BACKEND: JVM_IR
// WITH_REFLECT
// LANGUAGE: +ContextParameters +CallableReferencesToContextual

class Formatter(private val suffix: String) {
    context(prefix: String)
    fun format(value: String): String = prefix + value + suffix
}

fun box(): String {
    context("O") {
        if ((Formatter::format).returnType.toString() != "kotlin.String") return "return type"
    }
    return "OK"
}
