// WITH_STDLIB
// A statement whose generic library result is a value class is popped as the callee left it:
// kotlinc neither casts it to the box nor unboxes it.

// MODULE: lib
// FILE: Library.kt
package library

infix fun <T, U : T> T.shouldBe(expected: U?): T = this

// MODULE: main(lib)
// FILE: Main.kt
import library.shouldBe

OPTIONAL_JVM_INLINE_ANNOTATION
value class ServerId(val raw: String)

data class Pr(val hostServerId: ServerId, val count: Int)

fun check(pr: Pr) {
    pr.hostServerId shouldBe ServerId("host1")
    pr.count shouldBe 3
}

fun box(): String {
    check(Pr(ServerId("host1"), 3))
    return "OK"
}
