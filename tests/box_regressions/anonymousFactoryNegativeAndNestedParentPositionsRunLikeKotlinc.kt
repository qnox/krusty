
interface Token<T>
class Sink<in T>
class Box<T>
interface Holder<T>
interface Parent<T>
private fun <T> copy(value: T) = object : Token<T> {}
private fun <T> consumer(value: T): (T) -> String = { "OK" }
private fun <T> boxedConsumer(value: T): (Box<T>) -> String = { "OK" }
private fun <T> twice(value: T): ((T) -> String) -> String = { it(value) }
private fun <T> sink(value: T) = Sink<T>()
private fun <T> Holder<T>.nestedCopy() = object : Parent<MutableList<in T>> {}
fun input() = consumer(copy(7))
fun boxedInput() = boxedConsumer(copy(7))
fun twiceInput() = twice(copy(7))
fun contravariantContainer() = sink(copy(7))
fun invariantParent(value: Holder<Number>) = value.nestedCopy()
fun starParent(value: Holder<*>) = value.nestedCopy()
fun outParent(value: Holder<out Number>) = value.nestedCopy()
fun inParent(value: Holder<in Number>) = value.nestedCopy()
fun box(): String = (twiceInput()) { "OK" }
