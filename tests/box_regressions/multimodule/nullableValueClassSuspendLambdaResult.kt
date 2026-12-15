// WITH_STDLIB
// MODULE: api
// FILE: Api.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Key(val carrier: String)
OPTIONAL_JVM_INLINE_ANNOTATION
value class Query(val text: String)
interface Resolver { suspend fun resolve(query: Query): Key? }

fun <T> hold(block: suspend (Unit) -> T): suspend (Unit) -> T = block

// MODULE: main(api)

// FILE: Client.kt
fun inferred(resolver: Resolver) = hold { resolver.resolve(Query("OK")) }
fun declared(resolver: Resolver): suspend (Unit) -> Key? = { resolver.resolve(Query("OK")) }


// FILE: Runner.kt
import kotlin.coroutines.*

private class DelayedResolver : Resolver {
    private var waiting: Continuation<Key?>? = null
    override suspend fun resolve(query: Query): Key? = suspendCoroutine { waiting = it }
    fun finish(value: Key?) {
        val step = waiting ?: error("missing continuation")
        waiting = null
        step.resume(value)
    }
}

private class Completion : Continuation<Key?> {
    override val context = EmptyCoroutineContext
    var value: Key? = null
    var completed = false
    override fun resumeWith(result: Result<Key?>) {
        value = result.getOrThrow()
        completed = true
    }
}

private fun checkResult(block: suspend (Unit) -> Key?, resolver: DelayedResolver, expected: Key?) {
    val completion = Completion()
    block.startCoroutine(Unit, completion)
    check(!completion.completed)
    resolver.finish(expected)
    check(completion.completed && completion.value == expected)
}

fun box(): String {
    val resolver = DelayedResolver()
    checkResult(inferred(resolver), resolver, Key("OK"))
    checkResult(inferred(resolver), resolver, null)
    checkResult(declared(resolver), resolver, Key("OK"))
    checkResult(declared(resolver), resolver, null)
    return "OK"
}
