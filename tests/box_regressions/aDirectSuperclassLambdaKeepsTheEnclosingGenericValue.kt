
open class Carrier<T>(val stored: () -> T)
private fun <T> copy(value: T) = object : Carrier<T>({ value }) {}
fun box(): String = copy("OK").stored()
