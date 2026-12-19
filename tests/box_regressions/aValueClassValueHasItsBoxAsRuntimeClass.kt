// The runtime class of an unboxed value-class value is its box, not its carrier.

OPTIONAL_JVM_INLINE_ANNOTATION value class Meters(val amount: Int)
fun ofParameter(value: Meters) = value::class.simpleName
fun box(): String {
    val local = Meters(1)
    val fromLocal = local::class.simpleName
    val fromParameter = ofParameter(Meters(2))
    val same = local::class == Meters::class
    return if (fromLocal == "Meters" && fromParameter == "Meters" && same) "OK"
    else "value class literals: $fromLocal $fromParameter $same"
}
