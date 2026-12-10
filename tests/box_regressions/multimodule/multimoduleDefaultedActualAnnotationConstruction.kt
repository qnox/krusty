// LANGUAGE: +MultiPlatformProjects

// MODULE: common
// FILE: common.kt
expect annotation class Greeting()

fun greetingFromCommon(): Greeting = Greeting()

// MODULE: platform()()(common)
// FILE: platform.kt
actual annotation class Greeting(val first: String = "O", val second: String = "K")

fun box(): String {
    val constructed = greetingFromCommon()
    return constructed.first + constructed.second
}
