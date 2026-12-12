// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
interface Named {
    fun name(): String
    val suffix: String
    var counter: Int
}

expect open class Base() {
    fun name(): String
    val suffix: String
    var counter: Int
}

class Child : Base(), Named

fun describe(named: Named): String {
    named.counter += 2
    return named.name() + named.suffix + named.counter
}

// MODULE: platform()()(common)
// FILE: Platform.kt
actual open class Base {
    actual fun name(): String = "O"
    actual val suffix: String = "K"
    actual var counter: Int = 1
}

fun box(): String = if (describe(Child()) == "OK3") "OK" else "fail"
