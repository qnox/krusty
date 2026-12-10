open class Base {
    private fun pick(value: String): String = "private:" + value

    fun run(): String =
        if (this is Derived) pick(1) else "unexpected"
}

class Derived : Base() {
    fun pick(value: Int): String = "derived:" + value
}

fun box(): String {
    val result = Derived().run()
    return if (result == "derived:1") "OK" else "fail: $result"
}
