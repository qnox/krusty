// The program and a library body both read `Double.Companion`. The program has one instance of it.
import kotlin.math.nextUp
import kotlin.math.pow

fun box(): String {
    val zero = Double.fromBits(0L)
    if (zero.nextUp() != Double.fromBits(1L)) return "nextUp(0) = ${zero.nextUp()}"
    if (Double.fromBits(0x4000000000000000L).pow(3.0) != 8.0) return "pow"
    return "OK"
}
