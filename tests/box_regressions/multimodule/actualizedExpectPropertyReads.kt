// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
package p

expect class Letters {
    fun o(): String
    val k: String
}

fun read(value: Letters): String = value.k

interface Left {
    fun first(value: Letters): String
    val Letters.last: String
}

interface Right {
    fun first(value: Letters): String
    val Letters.last: String
}

interface Both : Left, Right

fun readLocal(value: Letters): String {
    class Local : Both {
        override fun first(value: Letters): String = value.o()
        override val Letters.last: String get() = this.k
    }
    val local = Local()
    return local.first(value) + with(local) { value.last }
}

interface Generic<T> {
    fun first(value: Letters): String = value.o()
    val Letters.last: String get() = this.k
}

interface Specific : Generic<Any?>

fun readSubstituted(receiver: Specific, value: Letters): String =
    receiver.first(value) + with(receiver) { value.last }

// MODULE: platform()()(common)
// FILE: Platform.kt
package p

class LetterSource {
    fun o(): String = "O"
    val k: String = "K"
}

actual typealias Letters = LetterSource

class Impl : Specific

fun box(): String {
    val value = LetterSource()
    if (read(value) != "K") return "common read"
    if (readLocal(value) != "OK") return "local override"
    return readSubstituted(Impl(), value)
}
