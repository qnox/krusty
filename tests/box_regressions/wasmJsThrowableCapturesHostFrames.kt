// TARGET_BACKEND: WASM_JS
package traces

private class CustomException(message: String) : RuntimeException(message)

private fun makeException(): Throwable = CustomException("made")

fun box(): String {
    val first = makeException()
    val second = IllegalStateException("other")
    val firstTrace = first.stackTraceToString()
    val secondTrace = second.stackTraceToString()
    if (!firstTrace.startsWith("traces.CustomException: made")) return "first header"
    if (!secondTrace.startsWith("kotlin.IllegalStateException: other")) return "second header"
    if (firstTrace.lines().none { it.contains("wasm://wasm/") }) return "first frames"
    if (secondTrace.lines().none { it.contains("wasm://wasm/") }) return "second frames"
    if (first.stackTraceToString() != firstTrace) return "changed stored frames"
    return "OK"
}
