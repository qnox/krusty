import kotlin.reflect.typeOf
interface Item
class Token(val label: String) : Item
var kind: () -> Any = { Any() }
inline fun <reified T : Item> defineFunc() {
kind = { typeOf<T>() }
}
fun box(): String {
defineFunc<Token>()
return if (kind().toString().contains("Token")) "OK" else "Fail"
}
