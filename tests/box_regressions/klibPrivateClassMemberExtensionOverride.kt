// MODULE: lib
// FILE: Library.kt
package fixture

interface View<T> {
    fun T.read(suffix: String): String
}

private class Hidden : View<String> {
    override fun String.read(suffix: String): String = this + suffix
}

fun makeView(): View<String> = Hidden()

open class OpenView<T> {
    open fun T.read(suffix: String): String = toString() + suffix
}

private class OverridingView : OpenView<String>() {
    override fun String.read(suffix: String): String = suffix + this
}

fun makeOpenView(override: Boolean): OpenView<String> =
    if (override) OverridingView() else OpenView()

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val view = makeView()
    if (with(view) { "O".read("K") } != "OK") return "interface override"
    val openView = makeOpenView(false)
    if (with(openView) { "O".read("K") } != "OK") return "published class"
    val overridingView = makeOpenView(true)
    return with(overridingView) { "K".read("O") }
}
