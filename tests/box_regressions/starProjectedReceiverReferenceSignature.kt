// A reference to a member of a star- or `out`-projected receiver signs each parameter and result
// through the capture: a type parameter alone as its bound, and one inside a classifier through
// that classifier's variance.

import kotlin.reflect.KCallable

interface Inv<M>
interface In<in M>
interface Out<out M>

class Sink<T> {
    fun invariant(x: Inv<T>): Int = 1
    fun contravariant(x: In<T>): Int = 2
    fun covariant(x: Out<T>): Int = 3
    fun nested(x: List<Inv<T>>): Int = 4
    fun result(): Inv<T>? = null
    fun direct(x: T): T = x
    val property: Inv<T>? = null
    fun <R> generic(r: R): Pair<T, R>? = null
    fun <R> genericBeside(x: Inv<T>, r: R): R = r
}

fun inferred(star: Sink<*>): Boolean {
    val pair: (String) -> Pair<Any?, String>? = star::generic
    return pair("K") == null
}

fun references(star: Sink<*>, projected: Sink<out CharSequence>): String {
    val references = listOf<KCallable<*>>(
        star::invariant,
        star::contravariant,
        star::covariant,
        star::nested,
        star::result,
        star::direct,
        star::property,
        projected::invariant,
        projected::result,
        Sink<*>::invariant,
        Sink<*>::result,
        Sink<*>::property,
    )
    return references.joinToString { it.name }
}

fun box(): String {
    val names = references(Sink<String>(), Sink<String>())
    val expected = "invariant, contravariant, covariant, nested, result, direct, property, " +
        "invariant, result, invariant, result, property"
    return if (names == expected && inferred(Sink<String>())) "OK" else names
}
