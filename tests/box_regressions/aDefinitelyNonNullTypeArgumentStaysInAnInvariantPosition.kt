// `X::class` of a reified `X` is a `KClass<X & Any>`. A type argument `T & Any` that such an argument
// fixes keeps its `& Any` in the solved call.
// Kotlin 2.4 types `X::class` as `KClass<X>` and rejects the call.
// KOTLINC_VERSION: [2.5.0,)

import kotlin.reflect.KClass

class Kind<T>(val name: String?)

val <T : Any> KClass<T>.kind: Kind<T> get() = Kind(simpleName)

fun <U> nameOf(kind: Kind<U>): String? = kind.name

inline fun <reified X> literalName(): String = nameOf(X::class.kind)!!

class O

class K

fun box(): String = literalName<O>() + literalName<K>()
