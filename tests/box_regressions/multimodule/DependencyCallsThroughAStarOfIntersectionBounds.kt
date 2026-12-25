// A library member calls a member of a star-projected receiver whose type parameter has several
// upper bounds, as ktor's `CloseToken` does through `CopyableThrowable<*>`. The captured type is
// the intersection of the bounds, which kotlinc serializes as `Any?` unless one bound is below
// the others.
// MODULE: lib
interface Copyable<T> where T : Throwable, T : Copyable<T> {
    fun createCopy(): T?
}

interface Narrow<T> where T : Iterable<String>, T : Collection<String> {
    fun narrowed(): T?
}

class Copy(val tag: String) : RuntimeException(tag), Copyable<Copy> {
    override fun createCopy(): Copy? = Copy(tag + "!")
}

class Names(private val names: List<String>) : Narrow<Names>, Collection<String> by names {
    override fun narrowed(): Names? = this
}

internal class Token(private val origin: Throwable?) {
    inline fun wrap(wrap: (Throwable) -> Throwable): Throwable? = when (val cause = origin) {
        null -> null
        is Copyable<*> -> cause.createCopy()
        else -> wrap(cause)
    }

    fun describe(): String? = wrap { IllegalStateException(it.message) }?.message
}

fun describe(origin: Throwable?): String? = Token(origin).describe()

fun sizeOf(narrow: Narrow<*>): Int? = narrow.narrowed()?.size

// MODULE: main(lib)
fun box(): String {
    if (describe(Copy("a")) != "a!") return "fail: copy ${describe(Copy("a"))}"
    if (describe(RuntimeException("b")) != "b") return "fail: wrap ${describe(RuntimeException("b"))}"
    if (describe(null) != null) return "fail: null"
    if (sizeOf(Names(listOf("x", "y"))) != 2) return "fail: size"
    return "OK"
}
