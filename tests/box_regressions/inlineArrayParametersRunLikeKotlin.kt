class ParameterElement
inline fun <T> readFirst(items: Array<T>, action: (T) -> String): String = action(items[0])
fun box(): String = readFirst(arrayOf(ParameterElement())) { "OK" }
