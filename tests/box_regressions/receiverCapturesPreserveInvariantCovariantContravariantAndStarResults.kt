
interface Token<A>
private fun <T> Token<T>.copy() = object : Token<T> {}
private fun <T> Token<T>.echo(value: T) = value
fun invariant(value: Token<Number>) = value.copy()
fun contravariant(value: Token<in Number>) = value.copy()
fun covariant(value: Token<out Number>) = value.copy()
fun star(value: Token<*>) = value.copy()
fun writable(value: Token<in Number>): Any? = value.echo(7)
fun box(): String {
    val numbers = object : Token<Number> {}
    val anything = object : Token<Any?> {}
    invariant(numbers)
    contravariant(anything)
    covariant(numbers)
    star(anything)
    return if (writable(anything) == 7) "OK" else "value"
}
