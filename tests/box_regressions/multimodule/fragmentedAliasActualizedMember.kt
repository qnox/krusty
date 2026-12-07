// LANGUAGE: +MultiPlatformProjects
// A common source calls a member of an `expect` class that an `actual typealias` actualizes with a
// class of the platform fragment; every target realizes the call as that class's member.

// MODULE: common
// FILE: Common.kt
expect class Greeter() {
    fun greet(name: String): String
    val punctuation: String
}

fun commonGreeting(greeter: Greeter, name: String): String =
    greeter.greet(name) + greeter.punctuation

// MODULE: platform()()(common)
// FILE: Platform.kt
class PlatformGreeter {
    fun greet(name: String): String = "O$name"
    val punctuation: String = "!"
}

actual typealias Greeter = PlatformGreeter

fun box(): String = if (commonGreeting(Greeter(), "K") == "OK!") "OK" else "fail"
