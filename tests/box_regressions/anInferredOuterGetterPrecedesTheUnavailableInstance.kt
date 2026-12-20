open class Carrier(val seed: String) {
    val value get() = seed
    fun copy(): Carrier = object : Carrier(value) {}
}
fun box(): String = Carrier("OK").copy().seed
