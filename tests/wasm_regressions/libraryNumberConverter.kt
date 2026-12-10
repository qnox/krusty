// PLATFORM-SPECIFIC: the JVM stdlib does not expose the shared Native/Wasm converter.
@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
fun decimal(value: Double): String = kotlin.internal.NumberConverter.convert(value)

@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
fun decimal(value: Float): String = kotlin.internal.NumberConverter.convert(value)

fun box(): String {
    val double = decimal(1e-5)
    if (double != "1.0E-5") return "Double: $double"
    val float = decimal(1e7f)
    if (float != "1.0E7") return "Float: $float"
    return "OK"
}
