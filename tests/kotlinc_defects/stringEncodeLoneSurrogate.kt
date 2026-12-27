// A lone surrogate is not text: `encodeToByteArray` writes it as U+FFFD (`EF BF BD`) on Kotlin/Native
// and as `?` on the JVM.
fun box(): String {
    val lone = charArrayOf('a', '\uD800', 'b').concatToString()
    val bytes = lone.encodeToByteArray()
    var text = ""
    for (index in bytes.indices) {
        if (index > 0) text += ","
        text += bytes[index].toInt()
    }
    return text
}
