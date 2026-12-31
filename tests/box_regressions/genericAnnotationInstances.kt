// WITH_STDLIB

package test

import kotlin.reflect.KClass

open class Base

annotation class One<T>

annotation class Two<K, V>(val s: String)

annotation class Covariant<out T>

annotation class Contravariant<in T>

annotation class Holder(
    val one: One<Int> = One(),
    val two: Two<String, List<String>> = Two("two"),
    val ones: Array<One<Number>> = [],
    val open: Covariant<Base> = Covariant(),
    val final: Covariant<String> = Covariant(),
    val contra: Contravariant<Base> = Contravariant(),
    val nested: Covariant<Covariant<Base>> = Covariant(),
    val array: Array<Covariant<Base>> = [],
    val literal: KClass<Covariant<Base>>,
    val projected: KClass<out Number> = Int::class,
    val used: Array<Two<in Number, *>> = [],
)

annotation class OfParameter<K : Any>(
    val literal: KClass<K>,
    val one: One<K> = One(),
    val ones: Array<One<out K>> = [],
)

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val holder = Holder(literal = Covariant::class as KClass<Covariant<Base>>)
    val parameterized = OfParameter(String::class)
    if (holder.two.s != "two") return "two: ${holder.two.s}"
    if (holder.projected != Int::class) return "projected"
    if (parameterized.literal != String::class) return "literal"
    return "OK"
}
