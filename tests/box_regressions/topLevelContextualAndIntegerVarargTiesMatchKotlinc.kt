
open class Root
class Leaf : Root()
class Crate<out T> : Root()
fun <T> crate(): Crate<T> = Crate<T>()

fun equal(vararg values: Crate<Leaf>) = "vararg"
fun equal(value: Crate<Leaf>) = "fixed"

fun narrower(vararg values: Crate<Leaf>) = "vararg"
fun narrower(value: Root) = "fixed"

fun integer(vararg value: Byte) = "vararg"
fun integer(value: Byte) = "fixed"

fun box(): String {
    val typed: Crate<Leaf> = crate()
    val actual =
        equal(typed) + "/" +
        equal(crate()) + "/" +
        narrower(typed) + "/" +
        narrower(crate()) + "/" +
        integer(1)
    return if (actual == "fixed/fixed/vararg/vararg/fixed") "OK" else actual
}
