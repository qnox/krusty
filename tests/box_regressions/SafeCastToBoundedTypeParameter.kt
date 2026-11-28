open class SafeCastBase
interface SafeCastMarker
class SafeCastBoth : SafeCastBase(), SafeCastMarker
class SafeCastOnlyMarker : SafeCastMarker

@Suppress("UNCHECKED_CAST")
fun <T : SafeCastMarker> boundedSafeCast(value: Any?): T? where T : SafeCastBase =
    value as? T

@Suppress("UNCHECKED_CAST")
fun <T> unboundedSafeCast(value: Any?): T? = value as? T

inline fun <reified T : SafeCastBase> reifiedSafeCast(value: Any?): T? = value as? T

fun box(): String {
    val both = SafeCastBoth()
    if (boundedSafeCast<SafeCastBoth>(both) !== both) return "matching class bound"
    if (boundedSafeCast<SafeCastBoth>(SafeCastOnlyMarker()) != null) return "interface bound alone"
    if (boundedSafeCast<SafeCastBoth>(Any()) != null) return "mismatched bounds"
    if (boundedSafeCast<SafeCastBoth>(null) != null) return "null input"
    if (unboundedSafeCast<Any?>(both) !== both) return "unbounded value"
    if (unboundedSafeCast<Any?>(null) != null) return "unbounded null"
    if (reifiedSafeCast<SafeCastBoth>(SafeCastBase()) != null) return "reified specializes the test"
    return "OK"
}
