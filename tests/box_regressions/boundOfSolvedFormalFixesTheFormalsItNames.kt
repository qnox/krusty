// WITH_STDLIB
// `T : (A) -> R` with `T = (String) -> Int` from the receiver fixes `R`, which no argument mentions.
interface Inv<E>

class Holder<E>(val value: E) : Inv<E>

fun <T : (A) -> R, R, A> Inv<T>.apply1(argument: A): String = "OK"

operator fun <T : (A) -> R, R, A> Inv<T>.invoke(argument: A): String = "OK"

fun box(): String {
    val holder: Inv<(String) -> Int> = Holder { text: String -> text.length }
    if (holder.apply1("x") != "OK") return "fail apply1"
    return holder("y")
}
