// WITH_STDLIB
// MODULE: library
// FILE: Library.kt
package library

interface Reader {
    fun read(index: Int): String
}

inline fun reader(crossinline text: (Int) -> String): Reader =
    object : Reader {
        private val callback: (Int) -> String = { index -> text(index + 1) }
        override fun read(index: Int): String = callback(index)
    }

// MODULE: main(library)
// FILE: Main.kt
import library.reader

fun box(): String {
    val calls = mutableListOf<Int>()
    val prefix = "seen:"
    val receiver = reader {
        calls.add(it)
        prefix + it
    }
    if (receiver.read(0) != "seen:1") return "first call"
    if (receiver.read(4) != "seen:5") return "second call"
    return if (calls == listOf(1, 5)) "OK" else calls.toString()
}
