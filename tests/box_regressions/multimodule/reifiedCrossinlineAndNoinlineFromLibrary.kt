// A reified inline function from another module is only callable by expanding its body, so its
// library has to serialize that body together with the `crossinline` and `noinline` flags of its
// parameters.
// MODULE: lib
// FILE: Lib.kt
package lib

inline fun <reified T, R> convert(value: Any, crossinline transform: (T) -> R): R = transform(value as T)

inline fun <reified T> choose(value: Any, noinline fallback: () -> T, other: () -> T): T =
    if (value is T) other() else fallback()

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
    val picked = choose<String>(1, { "O" }, { "x" })
    val kept = choose<String>("K", { "x" }, { "K" })
    return picked + kept
}
