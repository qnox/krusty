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

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val view = makeView()
    return with(view) { "O".read("K") }
}
