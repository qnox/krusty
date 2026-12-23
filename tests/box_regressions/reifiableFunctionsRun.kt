class Holder {
inline fun <reified T> holds(value: Any): Boolean = value is T
inline fun <T> plain(value: T, pick: (T) -> Boolean): Boolean = pick(value)
companion object {
inline fun <reified T : Any> pick(value: Any, fallback: T): T = value as? T ?: fallback
}
}
inline fun <reified T> matches(value: Any, label: String): String = if (value is T) label else "no"
inline fun <reified T, U> mixed(value: Any, other: U): U = if (value is T) other else other
inline fun <reified T> Any.asOrNull(): T? = this as? T
private inline fun <reified T> hidden(value: Any): Boolean = value is T
fun <T> generic(value: T): T = value
fun box(): String {
val holder = Holder()
val ok = holder.holds<String>("a") && Holder.pick("b", "c") == "b" && matches<String>("d", "e") == "e" &&
mixed<String, Int>("f", 1) == 1 && "g".asOrNull<String>() == "g" &&
hidden<String>("i") && generic(2) == 2 && holder.plain(3) { it == 3 }
return if (ok) "OK" else "fail"
}
