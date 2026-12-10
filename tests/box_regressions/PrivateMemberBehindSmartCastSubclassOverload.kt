open class Base {
    private fun pick(value: String): String = "private:" + value
    private fun narrow(value: Int): String = "private:" + value

    fun run(): String =
        if (this is Derived) pick(1) else "unexpected"

    fun runBothApplicable(): String =
        if (this is Derived) narrow(1) else "unexpected"
}

class Derived : Base() {
    fun pick(value: Int): String = "derived:" + value
    fun narrow(value: Number): String = "derived:" + value
}

fun box(): String {
    val result = Derived().run()
    if (result != "derived:1") return "fail: $result"
    // Both overloads apply to `narrow(1)`: the private `Base` one is the more specific, as in kotlinc.
    val both = Derived().runBothApplicable()
    return if (both == "private:1") "OK" else "fail: $both"
}
