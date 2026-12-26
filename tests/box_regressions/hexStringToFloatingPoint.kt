// KOTLINC_VERSION: [2.5.0,)
// Every case parses a hexadecimal floating-point string. The 2.4.21 Wasm `String.toDouble` goes
// through the JS `parseDouble`, which has no hexadecimal grammar, so kotlinc-wasm itself throws a
// NumberFormatException there; 2.5.0 parses with the common `FloatingPointParser`.
fun box(): String {
    if ("0x1.8p1".toDouble() != 3.0) return "double"
    if ("0x1p-1022".toDouble() != Double.MIN_VALUE * 4503599627370496.0) return "double min normal"
    if ("-0x1.fffffffffffffp1023".toDouble() != -Double.MAX_VALUE) return "double max"
    if ("0x1.8p1".toFloat() != 3.0f) return "float"
    if ("0x1.fffffep127".toFloat() != Float.MAX_VALUE) return "float max"
    return "OK"
}
