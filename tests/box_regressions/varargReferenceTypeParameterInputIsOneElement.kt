class Option<T>(val value: T) {
    fun <R> fold(ifSome: (T) -> R): R = ifSome(value)
}

// The input is the enclosing function's type parameter: no array can stand in for it, so the
// reference takes `listOf(element: T)`, never the whole-array `listOf(vararg elements: T)`.
fun <T> single(option: Option<T>): List<T> = option.fold(::listOf)

// The input is an array, so the vararg takes it whole.
fun <R> apply(array: Array<String>, ifArray: (Array<String>) -> R): R = ifArray(array)

fun only(vararg names: String): Int = names.size

fun <R> applyOne(name: String, ifOne: (String) -> R): R = ifOne(name)

fun box(): String {
    if (single(Option("a")) != listOf("a")) return "single"
    if (apply(arrayOf("a", "b"), ::listOf) != listOf("a", "b")) return "whole array"
    if (applyOne("a", ::only) != 1) return "only vararg"
    return "OK"
}
