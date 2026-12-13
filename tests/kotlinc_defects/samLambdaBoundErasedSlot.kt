interface Left
interface Right
class Both : Left, Right
fun interface Pair2<T> { fun of(first: T, second: T): Int }

fun <T> call(value: T, pair: Pair2<T>): Int = pair.of(value, value)

fun <T> measure(value: T): Int where T : Left, T : Right =
    call(value) { a: Right, b: Right -> if (a === b) 1 else 0 }

fun <T> measureArray(value: Array<T>): Int where T : Left, T : Right =
    call(value) { a: Array<out Right>, b: Array<out Right> -> if (a === b) 1 else 0 }

fun box(): String = if (measure(Both()) == 1 && measureArray(arrayOf(Both())) == 1) "OK" else "same"
