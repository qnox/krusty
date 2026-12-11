// Library string functions read the receiver's `length` inside their own bodies, and the program
// reads it too.
fun box(): String {
    val text = "Kotlin"
    if (text.length != 6) return "FAIL length"
    if ("42".toInt() != 42) return "FAIL toInt"
    if ("-7".toIntOrNull() != -7) return "FAIL toIntOrNull"
    if ("4x".toIntOrNull() != null) return "FAIL toIntOrNull invalid"
    try {
        "".toInt()
        return "FAIL empty accepted"
    } catch (e: NumberFormatException) {
    }
    if (text.substring(1, 3) != "ot") return "FAIL substring"
    if (text.substring(4) != "in") return "FAIL substring tail"
    return "OK"
}
