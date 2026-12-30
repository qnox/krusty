open class B {
    open val String.e get() = 0
}

fun box(): String {
    class L {
        val String.e get() = length
        val <T> List<T>.head get() = first()
        val Int.doubled get() = this * 2
        fun read() = "ab".e + listOf(3).head + 4.doubled
    }
    class C : B() {
        override val String.e get() = length
        fun read() = "abc".e
    }
    val o = object {
        val String.e get() = length
        fun read() = "abcd".e
    }
    val outside = with(L()) { "abcde".e }
    val result = "${L().read()} ${C().read()} ${o.read()} $outside"
    return if (result == "13 3 4 5") "OK" else result
}
