// A dependency class implementing a suspend function interface (`suspend (String) -> Label`),
// a dependency `suspend fun` returning `T & Any`, and a dependency `open suspend fun` returning a
// value class across modules.
// MODULE: library
// FILE: Library.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

OPTIONAL_JVM_INLINE_ANNOTATION
value class Token(val raw: String)

class Label(val raw: String)

open class OpenDependencyBase {
    open suspend fun produce(): Token = Token("OK")
}

interface GenericSuspendSource<T> {
    suspend fun fetch(value: T): T & Any
}

class StringSuspendSource : GenericSuspendSource<String?> {
    override suspend fun fetch(value: String?): String = value ?: "fallback"
}

class SuspendTokenFactory : suspend (String) -> Label {
    override suspend fun invoke(p1: String): Label = Label(p1)
}

open class SuspendDefaultBase {
    open suspend fun withDefault(tag: String = "OK"): String = tag
}

fun runSuspend(block: suspend () -> String): String {
    var result: Result<String>? = null
    block.startCoroutine(object : Continuation<String> {
        override val context: CoroutineContext get() = EmptyCoroutineContext
        override fun resumeWith(r: Result<String>) {
            result = r
        }
    })
    return result!!.getOrThrow()
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

suspend fun invokeFactory(fn: suspend (String) -> Label): Label = fn("OK")

fun box(): String = runSuspend {
    val fromDep = OpenDependencyBase().produce().raw

    val factory = SuspendTokenFactory()
    val fromFactory = invokeFactory(factory).raw

    val fetched = StringSuspendSource().fetch(null)
    val explicitDefault = SuspendDefaultBase().withDefault("OK")

    if (fromDep == "OK" && fromFactory == "OK" && fetched == "fallback" && explicitDefault == "OK") {
        "OK"
    } else {
        "fail: $fromDep / $fromFactory / $fetched / $explicitDefault"
    }
}
