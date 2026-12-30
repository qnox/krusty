// A SAM constructor whose lambda waits for the enclosing generic call leaves the interface's
// type argument open: the call's receiver fixes it, and the lambda parameter has that type.
fun interface Check<T> {
    fun accepts(value: T): Boolean
}

fun <T> List<T>.keepAll(check: Check<T>): List<T> = filter { check.accepts(it) }

fun keepEmpty(items: List<String>): List<String> = items.keepAll(Check { it.isEmpty() })

fun keepLong(items: List<String>): List<String> = items.keepAll(Check { it.length > 2 })

fun box(): String {
    val empty = keepEmpty(listOf("", "a", ""))
    if (empty != listOf("", "")) return "empty $empty"
    val long = keepLong(listOf("ccc", "a", "bbbb"))
    if (long != listOf("ccc", "bbbb")) return "long $long"
    return "OK"
}
