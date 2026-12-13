interface Fn<in A, out B>
class Id<T> : Fn<T, T>
fun <T> identity(): Fn<T, T> = Id()

fun <R> openCaller(): Fn<R, Any?> = identity()
fun <R : CharSequence> boundedCaller(): Fn<R, CharSequence> = identity()

fun <T> identityFunction(): (T) -> T = { it }

fun <R> openFunctionCaller(): (R) -> Any? = identityFunction()

fun box(): String {
    val widened: Fn<String, Any?> = identity()
    val narrowed: Fn<String, CharSequence> = identity()
    val open = openCaller<String>()
    val bounded = boundedCaller<String>()
    if (!(widened is Id<*> && narrowed is Id<*> && open is Id<*> && bounded is Id<*>)) return "classifier"

    val widenedFunction: (String) -> Any? = identityFunction()
    val openFunction = openFunctionCaller<String>()
    if (widenedFunction("O") != "O" || openFunction("K") != "K") return "function"
    return "OK"
}
