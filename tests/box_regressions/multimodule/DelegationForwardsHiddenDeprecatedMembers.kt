// MODULE: lib
// FILE: Library.kt
package library

interface Source {
    @Deprecated("hidden", level = DeprecationLevel.HIDDEN)
    fun cancel(cause: Throwable?)

    fun cancel(cause: Any?): String

    fun name(): String
}

class Plain : Source {
    override fun cancel(cause: Throwable?) {}

    override fun cancel(cause: Any?): String = "visible"

    override fun name(): String = "plain"
}

// MODULE: main(lib)
// FILE: Main.kt
import library.Plain
import library.Source

class Wrapper(private val delegate: Source = Plain()) : Source by delegate

fun box(): String {
    val wrapper = Wrapper()
    if (wrapper.name() != "plain") return "name ${wrapper.name()}"
    if (wrapper.cancel("x") != "visible") return "cancel"
    return "OK"
}
