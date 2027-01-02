// A generic function returning `KFunction1` takes its type arguments from the function-typed
// parameter its result is passed to.

import kotlin.reflect.KFunction1
import kotlin.reflect.KFunction2

class Segment<E>(val value: E)

fun <E> same(segment: Segment<E>): Segment<E> = segment

fun <E> numbered(id: Long, segment: Segment<E>): Segment<E> = segment

fun <E> unaryFactory(): KFunction1<Segment<E>, Segment<E>> = ::same

fun <E> binaryFactory(): KFunction2<Long, Segment<E>, Segment<E>> = ::numbered

class Channel<E>(private val head: Segment<E>) {
    private fun unary(create: (Segment<E>) -> Segment<E>): E = create(head).value

    private fun binary(create: (Long, Segment<E>) -> Segment<E>): E = create(1L, head).value

    fun first(): E = unary(unaryFactory())

    fun second(): E = binary(binaryFactory())
}

// A result that is several function types takes the one with the parameter's shape.
class Dual<T> : () -> String, (T) -> String {
    override fun invoke() = "zero"

    override fun invoke(value: T) = "one"
}

fun <T> dual(): Dual<T> = Dual()

fun take(create: (Int) -> String) = create(1)

fun dualResult() = take(dual())

// Each branch of a conditional argument is a result the parameter binds.
interface Cell<E>

class Filled<E> : Cell<E>

fun <E> cell(): Filled<E> = Filled()

fun occupy(cell: Cell<Int>) = 1

fun chosen(first: Boolean) = occupy(if (first) cell() else cell())

fun box(): String {
    val channel = Channel(Segment("OK"))
    if (dualResult() != "one") return "dual"
    if (chosen(true) + chosen(false) != 2) return "chosen"
    return if (channel.first() == "OK") channel.second() else "no"
}
