
interface Token<T>
interface Bounded<T : Number>
class Box<T>(val item: T)
private fun <T> Token<T>.copy() = object : Token<T> {}
private fun <T : Number> Bounded<T>.copy() = object : Bounded<T> {}
private fun functionCopy() = object : () -> String {
    override fun invoke(): String = "OK"
}
fun bounded(value: Bounded<*>) = value.copy()
fun writtenStar(value: Token<*>) = value
fun nested(value: Token<Number>) = listOf(value.copy())
fun invariantNested(value: Token<Number>) = Box(value.copy())
fun callback(value: Token<Number>) = { value.copy() }
fun functionParent() = functionCopy()
fun box(): String {
    val value = object : Token<Number> {}
    val boundedValue = object : Bounded<Int> {}
    bounded(boundedValue)
    writtenStar(value)
    callback(value)()
    invariantNested(value).item
    return if (nested(value).size == 1 && functionParent()() == "OK") "OK" else "size"
}
