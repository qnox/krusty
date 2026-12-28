// WITH_STDLIB
// A library call's erased result that a closing lambda returns is narrowed once, by the lambda
// before its locals end: the frame's locals cover the cast.

// MODULE: lib
// FILE: Library.kt
package library

infix fun <T, U : T> T.shouldBe(expected: U?): T = this

// MODULE: main(lib)
// FILE: Main.kt
import java.io.Closeable
import library.shouldBe

class Bundle(val directory: String, private val onClose: () -> Unit) : Closeable {
    override fun close() = onClose()
}

var closed = false

fun check() {
    val bundle = Bundle("/opt") { closed = true }
    bundle.use { b ->
        b.directory shouldBe "/opt"
    }
}

fun box(): String {
    check()
    return if (closed) "OK" else "not closed"
}
