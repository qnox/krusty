// MODULE: lib
// FILE: lib.kt
package fixtures

open class Base {
    fun echo(message: Any?, trailingNewline: Boolean = true, err: Boolean = false): String =
        "$message/$trailingNewline/$err"
}

abstract class Mid : Base()

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

class Listener(val sink: (String) -> String)

class App : Mid() {
    fun listener(): Listener = Listener(::echo)
}

fun box(): String {
    val result = App().listener().sink("hi")
    return if (result == "hi/true/false") "OK" else result
}
