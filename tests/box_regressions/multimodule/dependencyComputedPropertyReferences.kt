// WITH_STDLIB
// MODULE: library
// FILE: Library.kt
package library

private class Label(private val value: String) {
    val text: String get() = "[$value]"
}

fun readReferences(first: String, second: String): String {
    val bound = Label(first)::text
    val unbound = Label::text
    return bound.get() + unbound.get(Label(second)) + ":" + unbound.name
}

// MODULE: main(library)
// FILE: Main.kt
import library.readReferences

fun box(): String {
    val actual = readReferences("first", "second")
    return if (actual == "[first][second]:text") "OK" else actual
}
