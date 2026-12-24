// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package capture

interface TextSource {
    val text: String
}

@Suppress("NOTHING_TO_INLINE")
inline fun captureText(value: String): TextSource = object : TextSource {
    override val text: String
        get() = value
}

fun newTextSource(text: String): TextSource = captureText(text)
// MODULE: main(lib)
// FILE: Consumer.kt
import capture.newTextSource

fun box(): String {
    val first = newTextSource("O")
    val second = newTextSource("K")
    return first.text + second.text
}
