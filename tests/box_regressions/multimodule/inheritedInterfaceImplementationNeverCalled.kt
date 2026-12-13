// WITH_STDLIB
// A dependency's private class implements a public interface member with a final member it
// inherits from its public superclass, and the program never calls that member, as
// kotlinx.coroutines' CompletableDeferredImpl implements Deferred.getCompletionExceptionOrNull
// with JobSupport.getCompletionExceptionOrNull (reached from `CompletableDeferred<Int>()`).
// MODULE: lib
// FILE: lib.kt
package lib

interface Deferred {
    fun getCompleted(): Int
    fun getCompletionExceptionOrNull(): Throwable?
}

open class JobSupport {
    protected var state: Any? = null
    fun getCompletionExceptionOrNull(): Throwable? = state as? Throwable
}

private class DeferredImpl : JobSupport(), Deferred {
    override fun getCompleted(): Int = state as Int
    fun complete(value: Int) { state = value }
}

fun completed(value: Int): Deferred = DeferredImpl().apply { complete(value) }

// MODULE: main(lib)
// FILE: main.kt
import lib.completed

fun box(): String = if (completed(41).getCompleted() + 1 == 42) "OK" else "fail"
