package traces

private class CustomException(message: String) : RuntimeException(message)

private class NoArgumentException : RuntimeException()

private class SecondaryException : RuntimeException {
    constructor() : super()
}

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
    val empty = NoArgumentException()
    val secondary = SecondaryException()
    val emptyTrace = empty.stackTraceToString()
    val secondaryTrace = secondary.stackTraceToString()
    if (!emptyTrace.startsWith("traces.NoArgumentException")) return "empty header"
    if (!secondaryTrace.startsWith("traces.SecondaryException")) return "secondary header"
    if (emptyTrace.lines().none { it.contains("wasm://wasm/") }) return "empty frames"
    if (secondaryTrace.lines().none { it.contains("wasm://wasm/") }) return "secondary frames"
    if (empty.stackTraceToString() != emptyTrace) return "changed empty frames"
    return "OK"
}
