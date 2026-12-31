// WITH_STDLIB
// A try that ends a lambda and whose last statement is a library call returning a type parameter
// narrows that result once the try body's locals have closed, inside the protected region.

// MODULE: lib
// FILE: Library.kt
package library

infix fun <T, U : T> T.shouldBe(expected: U?): T = this

// MODULE: main(lib)
// FILE: Main.kt
import library.shouldBe

class Fingerprint(val sha256: String)

fun add(): Fingerprint = Fingerprint("SHA256:x")

fun run(block: () -> Unit) = block()

var done = false

fun check() {
    run {
        try {
            val fingerprint = add()
            val identities = listOf(fingerprint)
            identities[0].sha256 shouldBe fingerprint.sha256
        } finally {
            done = true
        }
    }
}

fun box(): String {
    check()
    return if (done) "OK" else "not run"
}
