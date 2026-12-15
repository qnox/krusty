// A library body whose class overrides a member of another class of the same library and calls a
// final member of that base through `super`, on every lane (on Native and Wasm the bodies are
// lowered from the library's KLIB).
// MODULE: lib
internal open class Printer {
    fun quote(value: String): String = "<$value>"

    open fun render(value: String): String = quote(value)
}

internal class SelectivePrinter(private val force: Boolean) : Printer() {
    override fun render(value: String): String = if (force) super.quote(value) else value
}

fun printBoth(): String = SelectivePrinter(true).render("a") + SelectivePrinter(false).render("b")

// MODULE: main(lib)
fun box(): String {
    val printed = printBoth()
    return if (printed == "<a>b") "OK" else printed
}
