// When an outer inline function copies a specialized anonymous object produced by an inner inline
// function without re-specializing that inner object at the outer call site, the copied `New`
// construction keeps substituted parameter types unless synchronized with the copy's erased
// constructor declaration.
interface Box<T> {
    fun value(): T
    fun tag(): Int
}

class Block(val n: Int)

inline fun <T> inner(x: T, crossinline f: () -> Int): Box<T> =
    object : Box<T> {
        override fun value(): T = x
        override fun tag(): Int = f()
    }

inline fun <R> outer(y: R, transform: (R) -> R): Box<R> =
    inner(transform(y)) { 42 }

fun box(): String {
    val b = outer(Block(333)) { it }
    return if (b.value().n == 333 && b.tag() == 42) "OK" else "FAIL"
}
