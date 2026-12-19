val value: String = "OK"
open class Carrier(val value: String)
fun copy(): Carrier = object : Carrier(value) {}
fun box(): String = copy().value
