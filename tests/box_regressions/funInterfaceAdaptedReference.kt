fun interface Greet {
    fun greet(name: String): String
}

fun hello(name: String, suffix: String = "!"): String = "Hello, $name$suffix"

fun box(): String {
    val greet = Greet(::hello)
    if (greet.greet("O") != "Hello, O!") return "fail: ${greet.greet("O")}"
    return "OK"
}
