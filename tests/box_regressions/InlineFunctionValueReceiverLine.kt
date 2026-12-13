// An inlined call whose function argument is a plain function value, not a lambda: the receiver
// is stored into the inline parameter slot with no line of its own.

fun <T> collect(emit: MutableList<T>.() -> Unit): List<T> = mutableListOf<T>().apply(emit)

fun box(): String {
    val added = collect<String> {
        add("O")
        add("K")
    }
    return added.joinToString("")
}
