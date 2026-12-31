// The program and a library body both call `Double.fromBits`, an extension of the companion. The
// library body links to the function the program's call already emitted.
import kotlin.math.ln

fun box(): String {
    val zero = Double.fromBits(0L)
    val one = Double.fromBits(0x3ff0000000000000L)
    if (ln(one) != zero) return "ln(1) = ${ln(one)}"
    if (Float.fromBits(0x3f800000) != 1.0f) return "Float.fromBits"
    return "OK"
}
