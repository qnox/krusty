// WITH_STDLIB
// A call whose declared result differs from the call site's only in type arguments is read as
// it is: no coercion lengthens the scope of a local that is live across a suspension.

// MODULE: lib
// FILE: Library.kt
package library

import kotlin.reflect.KClass

interface Provider {
    suspend fun actions(id: String): List<String>
}

interface Registry {
    fun <T : Any> get(id: String, type: KClass<T>): T
}

inline fun <reified T : Any> Registry.get(id: String): T = get(id, T::class)

// MODULE: main(lib)
// FILE: Main.kt
import library.Provider
import library.Registry
import library.get
import kotlin.coroutines.*

class Service(private val registry: Registry) {
    suspend fun actions(id: String): List<String> {
        return try {
            val provider = registry.get<Provider>(id)
            provider.actions(id)
        } catch (ignored: Exception) {
            emptyList()
        }
    }
}

class Impl : Provider {
    override suspend fun actions(id: String): List<String> = listOf(id)
}

class Reg(private val provider: Provider) : Registry {
    @Suppress("UNCHECKED_CAST")
    override fun <T : Any> get(id: String, type: kotlin.reflect.KClass<T>): T = provider as T
}

var result = "not run"

fun box(): String {
    val service = Service(Reg(Impl()))
    val block: suspend () -> Unit = { result = service.actions("OK").single() }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
