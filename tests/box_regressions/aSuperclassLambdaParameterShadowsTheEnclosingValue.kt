
open class Carrier(val stored: (String) -> String)
fun box(): String {
    val value = "unselected"
    val copy = object : Carrier({ value -> value }) {}
    return copy.stored("OK")
}
