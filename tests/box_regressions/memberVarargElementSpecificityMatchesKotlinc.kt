
open class Root
class Leaf : Root()
class Crate<out T> : Root()
fun <T> crate(): Crate<T> = Crate<T>()

interface Pool<out T>
class Pooled<out T> : Pool<T>
fun <T> pooled(value: T): Pooled<T> = Pooled<T>()

class All<T> {
    fun equalRoot(vararg values: Root) = "vararg"
    fun equalRoot(value: Root) = "fixed"

    fun equalT(vararg values: T) = "vararg"
    fun equalT(value: T) = "fixed"

    fun narrower(vararg values: Crate<Leaf>) = "vararg"
    fun narrower(value: Root) = "fixed"

    fun covariant(vararg values: Crate<Leaf>) = "vararg"
    fun covariant(value: Crate<Root>) = "fixed"

    fun two(vararg values: Crate<Leaf>) = "vararg"
    fun two(first: Root, second: Root) = "fixed"

    fun leading(first: Crate<Leaf>, vararg rest: Crate<Leaf>) = "vararg"
    fun leading(first: Root, second: Root) = "fixed"

    fun defaults(value: Leaf = Leaf()) = "fixed"
    fun defaults(vararg value: Leaf) = "vararg"

    fun recorded(value: Pooled<Leaf>) = "exact"
    fun recorded(value: Pool<String>) = "contextual"
}

fun box(): String {
    val all: All<Root> = All()
    val typed: Crate<Leaf> = crate()
    val actual =
        all.equalRoot(typed) + "/" +
        all.equalT(typed) + "/" +
        all.narrower(typed) + "/" +
        all.narrower(crate()) + "/" +
        all.covariant(typed) + "/" +
        all.covariant(crate()) + "/" +
        all.two(typed, typed) + "/" +
        all.two(crate(), crate()) + "/" +
        all.leading(typed, typed) + "/" +
        all.defaults() + "/" +
        all.defaults(Leaf()) + "/" +
        all.recorded(pooled(Leaf()))
    return if (actual == "fixed/fixed/vararg/vararg/vararg/vararg/vararg/vararg/vararg/fixed/fixed/exact") {
        "OK"
    } else {
        actual
    }
}
