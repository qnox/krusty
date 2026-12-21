// A library body whose class overrides an open member of another class of the same library and
// calls that member and a final one through `super`, on every lane (on Native and Wasm the body
// is lowered from the library's KLIB). The open member stays a non-virtual call: the overriding
// class would recurse into itself otherwise.
// MODULE: lib
internal open class Printer {
    fun quote(value: String): String = "<$value>"

    open fun render(value: String): String = quote(value)
}

internal class QuotingPrinter : Printer() {
    override fun render(value: String): String = "[" + super.render(value) + "]" + super.quote(value)
}

fun printOnce(): String = QuotingPrinter().render("a")

// MODULE: main(lib)
fun box(): String {
    val printed = printOnce()
    return if (printed == "[<a>]<a>") "OK" else printed
}
