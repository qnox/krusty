// WITH_STDLIB

class Option<out T>(val value: T?) {
    fun <R> fold(ifEmpty: () -> R, ifSome: (T) -> R): R =
        if (value == null) ifEmpty() else ifSome(value)
}

// The reference's input is the enclosing function's `T`, not a variable of the `fold` call, so
// `::listOf` takes one element and the result is `List<T>`.
fun <T> List<Option<T>>.flatten(): List<T> = flatMap { it.fold(::emptyList, ::listOf) }

fun box(): String {
    val flat = listOf(Option("a"), Option(null), Option("b")).flatten()
    return if (flat == listOf("a", "b")) "OK" else "Fail: $flat"
}
