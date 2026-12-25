class Top(val name: String) {
    fun greet(other: String?): String = name + other
    inner class Member(val piece: String?) { fun join(tail: String): String = name + piece + tail }
}
fun outer(label: String): String {
    class Local(val first: String, val second: String?) {
        inner class Part(val piece: String) {
            fun join(tail: String): String = piece + first + tail
        }
        fun tag(prefix: String): String = prefix + label + second
    }
    val probe = object {
        val size: String = label
        fun echo(text: String?): String = text + size
    }
    val nested = run {
        data class Pair2(val left: String, val right: String?)
        Pair2("l", null).copy(right = "r").right
    }
    val local = Local("a", null)
    return local.tag("p") + local.Part("x").join("y") +
        probe.echo(null) + nested
}
suspend fun echo(text: String): String = text
suspend fun fetch(text: String): String {
    val first = echo(text)
    return first + echo(text)
}
fun box(): String {
    val result = outer("q") + Top("t").greet(null) + Top("u").Member(null).join("v")
    return if (result == "pqnullxaynullqrtnullunullv") "OK" else "fail: $result"
}
