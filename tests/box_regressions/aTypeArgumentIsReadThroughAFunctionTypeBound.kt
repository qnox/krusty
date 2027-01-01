// `R` appears only in `T`'s function-type bound, so the function bound to `T` supplies it.

class Holder<E>(val value: E)

fun <T : (A) -> R, R, A> apply(block: T, argument: A): R = block(argument)

fun <T : (A) -> R, R, A> Holder<T>.invoke2(argument: A): R = value(argument)

operator fun <T : (A1, A2) -> R, R, A1, A2> Holder<T>.invoke(first: A1, second: A2): R =
    value(first, second)

fun box(): String {
    val length: (String) -> Int = { it.length }
    val join: (String, String) -> String = { a, b -> a + b }
    val applied: Int = apply(length, "abc")
    val member: Int = Holder(length).invoke2("ab")
    val joined: String = Holder(join)("O", "K")
    return if (applied == 3 && member == 2) joined else "$applied,$member,$joined"
}
