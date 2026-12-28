interface Top

interface Common : Top

abstract class BaseClass : Common

interface BaseInterface : Common

class First : BaseClass(), BaseInterface

class Second : BaseClass(), BaseInterface

fun <T> pick(first: T, second: T): T = first

fun interface Consumer<T : Top> {
    fun accept(value: T)
}

class Holder<T : Top> {
    var received = 0

    @Suppress("UNCHECKED_CAST")
    fun consume(consumer: Consumer<in T>) {
        consumer.accept(First() as T)
        received++
    }
}

fun accept(value: Top) {}

fun example(input: Int): Int {
    val holder = when (input) {
        0 -> Holder<First>()
        else -> Holder<Second>()
    }
    holder.consume { }
    holder.consume(::accept)
    return holder.received
}

fun box(): String {
    val chosen = pick(First(), Second())
    val describe = { suffix: Int -> chosen }
    if (describe(1) !== chosen) return "fail: lambda result"
    if (example(0) != 2) return "fail: consumers"
    return "OK"
}
