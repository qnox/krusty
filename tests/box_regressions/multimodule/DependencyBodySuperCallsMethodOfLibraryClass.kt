// A library body whose class overrides a method of another class of the same library and calls
// the base implementation through `super` (the base method overrides nothing of a dependency),
// on every lane (on Native and Wasm the bodies are lowered from the library's KLIB).
// MODULE: lib
internal open class Printer {
    open fun quote(value: String): String = "<$value>"
}

internal class SelectivePrinter(private val force: Boolean) : Printer() {
    override fun quote(value: String): String = if (force) super.quote(value) else value
}

fun printBoth(): String = SelectivePrinter(true).quote("a") + SelectivePrinter(false).quote("b")

// MODULE: main(lib)
fun box(): String {
    val printed = printBoth()
    return if (printed == "<a>b") "OK" else printed
}
