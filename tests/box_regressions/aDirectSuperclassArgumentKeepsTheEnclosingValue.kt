
open class Carrier<T>(val value: T)
private fun <T> copy(value: T) = object : Carrier<List<T>>(listOf(value)) {}
fun box(): String {
    copy("OK")
    return "OK"
}
