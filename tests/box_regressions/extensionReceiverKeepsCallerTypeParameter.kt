// WITH_STDLIB

// An extension whose receiver is a supertype of the call's receiver (`Collection<T>` read from
// `List<Q>`) binds `T` to the caller's own type parameter `Q`, not to `Any`.
fun <Q> copyOf(list: List<Q>) = list.toMutableList()

// The supertype may permute the receiver's arguments: `Swapped<Y, X>` is a `Twin<X, Y>`, so
// `first()` binds `F` to `X` by which argument it is, not by its position in `Swapped`.
open class Twin<F, S>(val first: F, val second: S)

class Swapped<A, B>(a: A, b: B) : Twin<B, A>(b, a)

fun <F, S> Twin<F, S>.firstOfTwin(): F = first

fun <X, Y> firstOf(swapped: Swapped<Y, X>): X = swapped.firstOfTwin()

fun box(): String {
    val copy: MutableList<Boolean> = copyOf(listOf(true))
    copy.add(false)
    if (copy != listOf(true, false)) return "Fail: $copy"
    val first: Int = firstOf(Swapped("y", 1))
    return if (first == 1) "OK" else "Fail: $first"
}
