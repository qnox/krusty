interface Context {
    val size: Int
}

object Empty : Context {
    override val size: Int get() = 0
}

class Sized(override val size: Int) : Context

operator fun Context.plus(other: Context): Context = Sized(size + other.size)

operator fun Context.plus(others: List<Int>): Context = Sized(size + others.size)

fun join(left: Context, right: Context): Context = left + right

fun join(left: Context, rights: List<Int>): Context = left + rights

fun total(contexts: List<Context>): Context = contexts.fold(Empty, Context::plus)

fun joined(contexts: List<Context>): Context = contexts.fold(Empty, ::join)

fun box(): String {
    val contexts = listOf(Sized(2), Sized(3))
    val total = total(contexts).size
    val joined = joined(contexts).size
    return if (total == 5 && joined == 5) "OK" else "Fail: $total $joined"
}
