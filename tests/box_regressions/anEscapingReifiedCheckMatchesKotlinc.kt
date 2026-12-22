interface Item
class Token(val label: String) : Item
class Root(val label: String) : Item
var check: (Item) -> Boolean = { false }
inline fun <reified T : Item> defineFunc() {
check = { it is T }
}
fun box(): String {
defineFunc<Token>()
val token = Token("t")
val root = Root("r")
return if (check(token) && !check(root)) "OK" else "Fail"
}
