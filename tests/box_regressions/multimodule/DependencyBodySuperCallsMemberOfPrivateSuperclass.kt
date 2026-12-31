// A library body whose class extends a class private to its file, which overrides a member of a
// public base, calls the private superclass's member through `super`, on every lane (on Native
// and Wasm the bodies are lowered from the library's KLIB).
// MODULE: lib
open class Base {
    open fun render(value: String): String = value
}

private open class Quoting : Base() {
    override fun render(value: String): String = "<$value>"
}

private class Loud : Quoting() {
    override fun render(value: String): String = super.render(value).uppercase()
}

fun renderLoud(): String = Loud().render("a")

// MODULE: main(lib)
fun box(): String {
    val rendered = renderLoud()
    return if (rendered == "<A>") "OK" else rendered
}
