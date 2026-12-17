// A functional-interface lambda written in an inline function's body is a class of its own, whatever
// the language version: the function's callers regenerate it.
fun interface Plain<T> { fun accept(t: T) }

var seen = ""

fun use(p: Plain<String>) { p.accept("a") }
fun usef(p: (String) -> Unit) { p("b") }

inline fun viaLiteral() { use { seen += it } }
inline fun viaFunction() { usef { seen += it } }
inline fun viaConstructor(): Plain<String> = Plain { seen += it }

fun box(): String {
    viaLiteral()
    viaFunction()
    viaConstructor().accept("c")
    return if (seen == "abc") "OK" else seen
}
