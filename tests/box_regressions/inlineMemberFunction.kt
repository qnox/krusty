// WITH_STDLIB
// An inline member function with no reified type parameter and no function parameter, calling a
// `@PublishedApi internal` member: the result is the same as that of an ordinary member call.

class Greeter(val name: String) {
    inline fun greet(): String = build("O")

    @PublishedApi internal fun build(prefix: String): String = prefix + name
}

fun box(): String {
    val greeter = Greeter("K")
    val first = greeter.greet()
    if (first != greeter.build("O")) return "Fail: inlined and direct calls differ: $first"
    return first
}
