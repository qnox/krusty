
open class Carrier<T>(val stored: () -> T)
typealias Nested<T> = Carrier<List<T>>
private fun <T> copy(value: T) = object : Nested<T>({ { listOf(value) }() }) {}
fun box(): String = copy("OK").stored().single()
