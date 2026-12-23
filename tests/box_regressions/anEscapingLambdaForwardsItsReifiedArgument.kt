interface Item
class Token(val label: String) : Item
class Root(val label: String) : Item
var accepted: (Item) -> Boolean = { false }
inline fun <reified T : Item> accept(value: Item): Boolean = value is T
inline fun <reified T : Item> defineFunc() {
    accepted = { accept<T>(it) }
}
fun box(): String {
    defineFunc<Token>()
    val token = Token("t")
    val root = Root("r")
    return if (accepted(token) && !accepted(root)) "OK" else "Fail"
}
