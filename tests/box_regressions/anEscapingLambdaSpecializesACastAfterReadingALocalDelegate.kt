interface Item
class Token : Item
class Root : Item
class Delegate(private val value: Any?) {
operator fun getValue(owner: Any?, property: Any?): Any? = value
}
var read: () -> Any? = { null }
inline fun <reified R : Item> install(value: Any?) {
val local by Delegate(value)
read = { local as? R }
}
fun box(): String {
install<Token>(Token())
val kept = read()
install<Token>(Root())
return if (kept is Token && read() == null) "OK" else "Fail"
}
