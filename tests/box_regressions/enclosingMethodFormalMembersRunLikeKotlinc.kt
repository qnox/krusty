
interface Token<T> { fun read(): T }
private fun <T> make(value: T) = object : Token<T> {
    val extra: T = value
    var nullable: T? = value
    override fun read(): T = value
}
private fun <T : Number> bounded(value: T) = object : Token<T> {
    val extra: T = value
    var nullable: T? = value
    override fun read(): T = value
}
class Declared<T>(var item: T)
class Plain(val value: Int, var text: String?)
fun box(): String {
    val first = make("OK")
    val number = bounded(7)
    first.nullable = null
    number.nullable = null
    return if (first.extra == "OK" && first.read() == "OK" && first.nullable == null &&
        number.extra == 7 && number.read() == 7 && number.nullable == null &&
        Declared("OK").item == "OK" && Plain(7, null).value == 7) "OK" else "value"
}
