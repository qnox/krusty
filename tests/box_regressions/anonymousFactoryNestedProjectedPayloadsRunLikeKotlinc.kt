
interface Token<T>
class Carrier<T>(val value: T)
private fun <T> innerCopy(value: T) = object : Token<T> {}
private fun <T> Carrier<T>.outView(): Carrier<out T> = this
private fun <T> Carrier<T>.inView(): Carrier<in T> = this
private fun <T> Carrier<T>.copy() = object : Token<T> {}
fun outResult() = Carrier(innerCopy(7)).outView().copy()
fun inResult() = Carrier(innerCopy(7)).inView().copy()
fun box(): String {
    outResult()
    inResult()
    return "OK"
}
