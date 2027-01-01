interface Box<E> {
    fun describe(): String
}

open class Weak<K>(val key: K) {
    inner class Empty<E> : Box<E> {
        override fun describe(): String = "$key"
    }

    fun implicit(): Box<Int> = Empty()

    fun explicit(): Box<K> = this.Empty()
}

class Named : Weak<String>("n") {
    fun inherited(): Box<Int> = Empty()
}

fun through(weak: Weak<String>): Box<Int> = weak.Empty()

fun <T> local(value: T): String {
    class Here<E> : Box<E> {
        override fun describe(): String = "$value"
    }
    val here: Box<Int> = Here()
    return here.describe()
}

fun box(): String {
    val weak = Weak("k")
    val result = weak.implicit().describe() + weak.explicit().describe() + through(weak).describe() +
        Named().inherited().describe() + local("l")
    return if (result == "kkknl") "OK" else result
}
