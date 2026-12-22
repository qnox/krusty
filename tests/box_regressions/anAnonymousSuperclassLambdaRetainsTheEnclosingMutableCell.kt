
open class Carrier(val stored: () -> String)
fun box(): String {
    var value = "before"
    val copy = object : Carrier({ value }) {}
    value = "OK"
    return copy.stored()
}
