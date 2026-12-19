class Boxed<E> {
    var last: E? = null
    fun resolve(value: E) { last = value }
}

class Host {
    fun <T> first(block: Boxed<T>.() -> Unit): Boxed<T> = Boxed<T>().also { it.block() }
    fun <U> second(value: Boxed<U>): U? = value.last
    fun test(): String = second(first { resolve("OK") }) ?: "fail"
}

fun box(): String = Host().test()
