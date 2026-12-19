
interface Token<T>
private fun copy() = object : Token<Number> {}
val callback get() = { copy() }
class GetterOwner {
    val callback get() = { copy() }
    fun callback() = { copy() }
}
fun box(): String {
    callback()
    GetterOwner().callback()
    GetterOwner().callback()()
    return "OK"
}
