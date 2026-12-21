// The `contracts/kt47300.kt` shape: inline GENERIC EXTENSIONS with function-typed parameters,
// one body passing a lambda literal to another inline fn (spliced at emission), the other
// carrying a `contract { }` block and a tail value-return — all safe standalone, so they emit
// as facade statics and the cross-file call links.
// FILE: Lib.kt
// OPT_IN: kotlin.contracts.ExperimentalContracts
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract
data class Content<out T>(val value: T)
fun <T> content(value: T) = Content(value)
@ExperimentalContracts
inline fun <R, T : R> Content<T>.getOrElse(
    onException: (exception: Exception) -> R,
): R = fold({ it }, onException)
@ExperimentalContracts
inline fun <R, T> Content<T>.fold(
    onContent: (value: T) -> R,
    onException: (exception: Exception) -> R,
): R {
    contract {
        callsInPlace(onContent, InvocationKind.AT_MOST_ONCE)
        callsInPlace(onException, InvocationKind.AT_MOST_ONCE)
    }
    return onContent(value)
}
// FILE: Main.kt
import kotlin.contracts.ExperimentalContracts
@ExperimentalContracts
fun box(): String {
    val t = content(1).getOrElse { 2 }
    if (t != 1) return "Failed: $t"
    return "OK"
}
