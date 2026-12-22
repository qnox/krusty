open class Carrier(val value: String) {
    fun copy(): Carrier = object : Carrier(value) {}
}
fun box(): String = Carrier("OK").copy().value
