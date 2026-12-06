// MODULE: library
// FILE: Library.kt
package capture

interface Text {
    val result: String
}

private inline fun make(prefix: String, crossinline suffix: () -> String): Text =
    object : Text {
        override val result: String get() = prefix + suffix()
    }

fun text(prefix: String, suffix: String): Text =
    make(prefix) { suffix }

// MODULE: main(library)
// FILE: Main.kt
import capture.text

fun box(): String {
    val first = text("O", "K")
    val second = text("X", "Y")
    if (second.result != "XY") return "second"
    return first.result
}
