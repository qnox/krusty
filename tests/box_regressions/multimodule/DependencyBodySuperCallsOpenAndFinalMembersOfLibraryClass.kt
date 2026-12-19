// A library body whose local class overrides an open member of another local class and calls that
// member and a final one through `super`, on every lane (on Native and Wasm the body is lowered
// from the library's KLIB, with both classes materialized by the unit). The open member stays a
// non-virtual call: the overriding class would recurse into itself otherwise.
// MODULE: lib
fun printOnce(): String {
    open class Printer {
        fun quote(value: String): String = "<$value>"

        open fun render(value: String): String = quote(value)
    }

    class QuotingPrinter : Printer() {
        override fun render(value: String): String = "[" + super.render(value) + "]" + super.quote(value)
    }
    return QuotingPrinter().render("a")
}

// MODULE: main(lib)
fun box(): String {
    val printed = printOnce()
    return if (printed == "[<a>]<a>") "OK" else printed
}
