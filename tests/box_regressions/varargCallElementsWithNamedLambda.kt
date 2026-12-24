// Several vararg elements that are calls with a fixed result type, followed by a named lambda
// argument, in a call whose result types a property read from another declaration.

class Adapter<T>(val value: T) {
    fun optional(): Adapter<T> = this
    fun read(): T = value
}

val LONG: Adapter<Long> = Adapter(7L)

fun <T> sequence(vararg members: Adapter<*>, construct: (Int) -> T): Adapter<T> =
    Adapter(construct(members.size))

val ADAPTER = sequence<Int>(LONG.optional(), LONG.optional(), construct = { it * 21 })

fun box(): String {
    val result = ADAPTER.read()
    return if (result == 42) "OK" else "FAIL $result"
}
