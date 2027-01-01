// A call on a builder's own receiver whose formal is bounded by the builder variable, and is
// reached only by a generic producer, is completed with the builder.

interface Inv<T> {
    fun <S : T> yieldAll(seq: Inv<S>)
}

class Collected<T> : Inv<T> {
    var seen: Int = 0

    override fun <S : T> yieldAll(seq: Inv<S>) {
        seen += 1
    }
}

@Suppress("UNCHECKED_CAST")
fun <K> make(): K = Collected<Any?>() as K

var count = 0

fun <U> build(block: Inv<U>.() -> Unit): U? {
    val target = Collected<U>()
    target.block()
    count += target.seen
    return null
}

fun constrain(t: Inv<String>) {}

fun box(): String {
    build {
        constrain(this)
        yieldAll(make())
        Unit
    }
    build {
        yieldAll(make())
        constrain(this)
    }
    return if (count == 2) "OK" else "Fail: $count"
}
