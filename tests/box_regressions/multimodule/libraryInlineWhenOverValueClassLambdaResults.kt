// A library inline function returns a `when` typed by its type parameter, whose arms are the
// results of lambda arguments that produce a value class. The consumer expands the function from
// the library's serialized call, so the `when` is typed by the erased parameter while its arms are
// the value class, carried as its value.

// MODULE: lib
// FILE: Library.kt
package fixture

OPTIONAL_JVM_INLINE_ANNOTATION
value class Outcome<out T> internal constructor(private val holder: Any?) {
    class Failed

    val isSuccess: Boolean get() = holder !is Failed

    @Suppress("UNCHECKED_CAST")
    fun getOrNull(): T? = if (holder !is Failed) holder as T else null

    companion object {
        internal fun <E> success(value: E): Outcome<E> = Outcome(value)
        internal fun <E> failure(): Outcome<E> = Outcome(Failed())
    }
}

class Cell<E>(private var item: Any?) {
    private val retry = Any()

    @Suppress("UNCHECKED_CAST")
    private inline fun <R> take(onElement: (E) -> R, onEmpty: () -> R): R {
        while (true) {
            val current = item
            return when {
                current === retry -> {
                    item = null
                    continue
                }
                current == null -> onEmpty()
                else -> onElement(current as E)
            }
        }
    }

    fun tryTake(): Outcome<E> = take({ element -> Outcome.success(element) }, { Outcome.failure() })
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    val full = Cell<String>("a").tryTake()
    if (full.getOrNull() != "a") return "fail element: ${full.getOrNull()}"
    if (!full.isSuccess) return "fail success"
    val empty = Cell<String>(null).tryTake()
    if (empty.isSuccess) return "fail empty"
    if (empty.getOrNull() != null) return "fail empty element"
    return "OK"
}
