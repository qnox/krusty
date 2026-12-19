open class Carrier(val value: String)
fun copy(value: String): Carrier = object : Carrier(value) {}
fun box(): String = copy("OK").value
