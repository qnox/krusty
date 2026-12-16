// A reified inline function from another module is only callable by expanding its body, so its
// library has to serialize that body together with the `crossinline` and `noinline` flags of its
// parameters, while continuing to serialize ordinary non-inline library functions and class
// methods with parameters.
// MODULE: lib
// FILE: Lib.kt
package lib

inline fun <reified T, R> convert(value: Any, crossinline transform: (T) -> R): R = transform(value as T)

inline fun <reified T> choose(value: Any, noinline fallback: () -> T): T =
    if (value is T) value else fallback()

inline fun <reified T> chooseOther(value: Any, noinline fallback: () -> T, other: () -> T): T =
    if (value is T) other() else fallback()

fun wrap(prefix: String, count: Int): String = "$prefix:$count"

class Formatter(private val sep: String) {
    fun join(first: String, second: String): String = "$first$sep$second"
}

// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun box(): String {
    if (convert<String, Int>("abc") { it.length } != 3) return "fail convert"
    try {
        convert<String, Int>(1) { it.length }
        return "fail cast"
    } catch (e: ClassCastException) {
    }
    if (choose<String>(1) { "fb" } != "fb") return "fail choose fallback"
    if (choose<String>("hit") { "x" } != "hit") return "fail choose value"
    val picked = chooseOther<String>(1, { "O" }, { "x" })
    val kept = chooseOther<String>("K", { "x" }, { "K" })
    if (wrap("n", 2) != "n:2") return "fail wrap"
    if (Formatter("-").join("a", "b") != "a-b") return "fail method"
    return picked + kept
}
