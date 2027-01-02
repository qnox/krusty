// LANGUAGE: +MultiPlatformProjects
// ISSUE: KT-88769
// An `expect` class whose `actual` implements an interface by delegation. The interface comes
// from a dependency and declares a default argument; one call leaves that argument out.

// MODULE: lib-common
interface Greeter {
    fun greet(times: Int, word: String = "K"): String
}

interface PoliteGreeter : Greeter

object Repeating : Greeter {
    override fun greet(times: Int, word: String): String {
        var text = ""
        for (round in 1..times) text += word
        return text
    }
}

// MODULE: lib-platform()()(lib-common)


// MODULE: app-common(lib-common)
expect class Host : PoliteGreeter {
    override fun greet(times: Int, word: String): String
}

// MODULE: app-platform(lib-platform)()(app-common)
actual class Host : PoliteGreeter, Greeter by Repeating

fun box(): String {
    val host = Host()
    if (host.greet(2, "ab") != "abab") return "Fail explicit word: ${host.greet(2, "ab")}"
    return "O" + host.greet(1)
}
