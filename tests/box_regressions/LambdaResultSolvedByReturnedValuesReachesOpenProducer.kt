// A lambda returning several values solves its result from the values that constrain it, and a
// returned producer nothing else constrains takes that result: the empty `none()` below is
// `List<Int>` whether it is the tail or a `return@` exit.
fun <T> none(): List<T> = emptyList()

fun <T> some(vararg values: T): List<T> = values.toList()

fun <T, R> Iterable<T>.collect(transform: (T) -> R): List<R> = map(transform)

fun tail(input: List<Int>) = input.collect {
    if (it == 0) return@collect some(it)
    none()
}

fun exit(input: List<Int>) = input.collect {
    if (it == 0) return@collect none()
    some(it)
}

fun box(): String {
    val fromTail: List<List<Int>> = tail(listOf(0, 1))
    val fromExit: List<List<Int>> = exit(listOf(0, 1))
    return if (fromTail == listOf(listOf(0), emptyList()) && fromExit == listOf(emptyList(), listOf(1))) "OK" else "fail"
}
