// A lambda converted to a `fun interface` that extends two function types runs the interface's
// default when it is called through the function type that default answers, also where another file
// declares the interface.

// FILE: dual.kt
fun interface Dual<T> : () -> String, (T) -> String {
    override fun invoke() = "zero"
}

// An interface below inherits the default.
fun interface Narrow<T> : Dual<T>

// FILE: main.kt
fun <T> dual(): Dual<T> = Dual { "one" }

fun take(create: (Int) -> String) = create(1)

fun none(create: () -> String) = create()

fun box(): String {
    val value = dual<Int>()
    if (take(dual()) != "one") return "take"
    if (value(1) != "one") return "one"
    if (value() != "zero") return "zero"
    if (none(value) != "zero") return "none"
    val narrow = Narrow<Int> { "two" }
    if (take(narrow) != "two") return "narrow one"
    if (none(narrow) != "zero") return "narrow none"
    return "OK"
}
