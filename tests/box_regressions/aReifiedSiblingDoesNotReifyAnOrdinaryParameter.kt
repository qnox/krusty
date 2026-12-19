interface Item
class Token : Item
var f: (Any) -> Any? = { null }
inline fun <T, reified R : Item> define() {
    f = { value -> if (value is R) value as? T else null }
}
fun box(): String {
    define<String, Token>()
    return if (f(Token()) is Token) "OK" else "Fail"
}
