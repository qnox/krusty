fun refs(vararg xs: String): Int = xs.size
fun ints(vararg xs: Int): Int = xs.size
fun anys(vararg xs: Any?): Int = xs.size

fun emptyFactory() = refs(*arrayOf())
fun emptyArraySpread() = refs(*emptyArray())
fun emptyMixed(a: Array<String>) = refs(*a, *arrayOf())
fun emptyArrayMixed(a: Array<String>) = refs(*a, *emptyArray())
fun emptyInts() = ints(*intArrayOf())
fun sized() = ints(*IntArray(2))
fun initialized() = ints(*IntArray(2) { it })
fun reference() = refs(*Array(2) { "a" })
fun nulls() = anys(*arrayOfNulls<Any>(2))
fun literal(s: String) = refs(*arrayOf(s, s))
fun local(a: IntArray) = ints(*a)
fun call() = ints(*make())
fun make() = IntArray(1)

fun box(): String {
    val shared = arrayOf("a", "b")
    val counted = listOf(
        emptyFactory(), emptyArraySpread(), emptyMixed(shared), emptyArrayMixed(shared),
        emptyInts(), sized(), initialized(), reference(), nulls(), literal("s"),
        local(IntArray(3)), call(),
    )
    return if (counted == listOf(0, 0, 2, 2, 0, 2, 2, 2, 2, 2, 3, 1)) "OK" else "fail: $counted"
}
