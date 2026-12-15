// MODULE: lib
package lib

var chosen = ""

interface Strategy<out T> {
    fun read(): T
}

abstract class Source {
    open fun <T> decode(strategy: Strategy<T>): T {
        chosen = "one-argument overload of the farther supertype"
        return strategy.read()
    }
}

abstract class AbstractSource : Source() {
    open fun <T> decode(strategy: Strategy<T>, previous: T? = null): T {
        chosen = "defaulted overload of the nearer supertype"
        return previous ?: strategy.read()
    }
}

// MODULE: main(lib)
import lib.*

class Seven : Strategy<Int> {
    override fun read(): Int = 7
}

class ListSource : AbstractSource()

fun <T> decodeFrom(strategy: Strategy<T>): T {
    val source: AbstractSource = ListSource()
    return source.decode(strategy)
}

fun box(): String {
    if (decodeFrom(Seven()) != 7) return "fail: value"
    return if (chosen == "one-argument overload of the farther supertype") "OK" else "fail: $chosen"
}
