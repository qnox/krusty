private class Wrapped(cause: Throwable) : RuntimeException("wrapped", cause)

fun box(): String {
    val first = IllegalArgumentException("first")
    val second = IllegalStateException("second")
    val throwable = Wrapped(first)
    val other = RuntimeException("other")
    if (throwable.suppressedExceptions.isNotEmpty()) return "fresh wrapper"
    throwable.addSuppressed(first)
    throwable.addSuppressed(second)
    if (throwable.message != "wrapped" || throwable.cause !== first) return "base fields"
    if (other.suppressedExceptions.isNotEmpty()) return "shared state"

    val entries = throwable.suppressedExceptions.toList()
    if (entries.size != 2 || entries[0] !== first || entries[1] !== second) return "entries"
    throwable.addSuppressed(first)
    if (entries.size != 2 || throwable.suppressedExceptions.size != 3) return "snapshot"
    return "OK"
}
