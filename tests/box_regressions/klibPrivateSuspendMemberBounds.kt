// MODULE: library
// FILE: Library.kt
package privatebounds

private interface Bound
private class Value : Bound

private interface Reader {
    suspend fun read(value: String): String
}

private class Local : Reader {
    override suspend fun read(value: String): String = value
}

private class GenericReader<T : Bound> {
    suspend fun <U : Bound> readGeneric(value: U): U = value
}

suspend fun runReader(value: String): String {
    val reader: Reader = Local()
    val input = Value()
    if (GenericReader<Value>().readGeneric(input) !== input) return "generic member returned another value"
    return reader.read(value)
}

// MODULE: main(library)
// FILE: Main.kt
import kotlin.coroutines.*
import privatebounds.runReader

fun box(): String {
    var result = "the coroutine did not complete"
    val work: suspend () -> String = { runReader("OK") }
    work.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}
