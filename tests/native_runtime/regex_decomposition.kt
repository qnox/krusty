// Kotlin's answers for `regex_decomposition.c`: the NFD of each code point that has one.
import java.text.Normalizer

fun box(): String = buildString {
    fun decomposed(codePoint: Int) {
        val text = String(Character.toChars(codePoint))
        val nfd = Normalizer.normalize(text, Normalizer.Form.NFD)
        val points = nfd.codePoints().toArray()
        if (points.size == 1 && points[0] == codePoint) return
        append("$codePoint: ${points.joinToString(" ")}")
        appendLine(if (points.size == 1) " single" else "")
    }
    for (codePoint in 0..0xFFFF) {
        if (codePoint in 0xD800..0xDFFF || codePoint in 0xAC00..0xD7A3) continue
        decomposed(codePoint)
    }
    for (codePoint in intArrayOf(0x1D15E, 0x1D1BF, 0x2F800, 0x2FA1D)) decomposed(codePoint)
    val whole = Normalizer.normalize(String(intArrayOf(0x1E69, 'a'.code, 0x212B), 0, 3), Normalizer.Form.NFD)
    appendLine("string: ${whole.codePoints().toArray().joinToString(" ")}")
}
