// A hexadecimal floating-point string through the four `String` conversions: the JVM and
// Kotlin/Native parse it, Kotlin/Wasm 2.4's decimal-only grammar does not.
fun box(): String {
    val double = try {
        "0x1.8p1".toDouble().toString()
    } catch (e: NumberFormatException) {
        "none"
    }
    val doubleOrNull = "0x1.8p1".toDoubleOrNull()?.toString() ?: "null"
    val float = try {
        "0x1.8p1".toFloat().toString()
    } catch (e: NumberFormatException) {
        "none"
    }
    val floatOrNull = "0x1.8p1".toFloatOrNull()?.toString() ?: "null"
    return "$double $doubleOrNull $float $floatOrNull"
}
