// Library file initializers that build a cache from a lambda over a factory whose result carries
// `out` projections, as kotlinx.serialization's `SERIALIZERS_CACHE` and
// `SERIALIZERS_CACHE_NULLABLE` do: the lambda's `Ser<out Any>?` is passed where the call binds `T`
// to `Any`, and an extension is called on a null-proven `Ser<out Any>?` whose `T` the call binds to
// `Any`, which the producer types `Ser<in Nothing?>`. On Native and Wasm the library bodies are
// lowered from its KLIB.
// MODULE: lib
import kotlin.reflect.KClass

interface Ser<T>

object Fixed : Ser<String>

val <T : Any> Ser<T>.nullable: Ser<T?>
    get() = object : Ser<T?> {}

fun lookup(type: KClass<*>): Ser<out Any>? = Fixed

class Cache<T>(val factory: (KClass<*>) -> Ser<T>?)

fun <T> createCache(factory: (KClass<*>) -> Ser<T>?): Cache<T> = Cache(factory)

val CACHE: Cache<out Any> = createCache { lookup(it) }

val CACHE_NULLABLE: Cache<Any?> = createCache { lookup(it)?.nullable as Ser<Any?>? }

// MODULE: main(lib)
fun box(): String {
    if (CACHE.factory(String::class) == null) return "cache"
    if (CACHE_NULLABLE.factory(String::class) == null) return "nullable cache"
    return "OK"
}
