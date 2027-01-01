// A library body calls `createCopy(): T?` of a `Copyable<*>` inside a `when` whose other branch is
// `Throwable?` (kotlinx.coroutines `CopyableThrowable`): the producer serializes the call at `Any?`
// while the call is typed by the bound's `Throwable?`. On Native and Wasm the body is lowered from
// the library's KLIB.
// MODULE: lib
interface Copyable<T> where T : Throwable, T : Copyable<T> {
    fun createCopy(): T?
}

class Failure(val text: String) : Throwable(text), Copyable<Failure> {
    override fun createCopy(): Failure? = Failure(text + "!")
}

fun recover(origin: Throwable?, fallback: Throwable): Throwable? =
    when (origin) {
        is Copyable<*> -> origin.createCopy()
        else -> fallback
    }

// MODULE: main(lib)
fun box(): String {
    val copied = recover(Failure("a"), RuntimeException("b"))
    if (copied !is Failure || copied.text != "a!") return "fail: $copied"
    val fallback = recover(RuntimeException("c"), RuntimeException("d"))
    return if (fallback?.message == "d") "OK" else "fail: $fallback"
}
