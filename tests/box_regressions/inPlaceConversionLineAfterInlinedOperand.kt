// WITH_STDLIB
// A `Char.code` whose receiver is an inlined call: kotlinc cannot move the receiver into the
// getter's body, so the getter's line follows it, on a `nop` of its own.
fun take(x: Int) = x

fun letter(): Char = 'a'

inline fun inlinedLetter(): Char = letter()

fun argument(): Int = take(inlinedLetter().code)

fun result(): Int = inlinedLetter().code

fun stored(): Int {
    val value = inlinedLetter().code
    return value
}

fun summed(): Int = inlinedLetter().code + 1

fun chosen(letters: List<Char>): Int = take(letters.first { it == 'b' }.code)

fun chosenResult(letters: List<Char>): Int = letters.first { it == 'b' }.code

fun observed(c: Char): Int = take(c.also { letter() }.code)

fun element(): IntArray = intArrayOf(inlinedLetter().code, 2)

fun character(): Char = inlinedLetter().code.toChar()

fun box(): String {
    val letters = listOf('a', 'b')
    val sum = argument() + result() + stored() + summed() + chosen(letters) +
        chosenResult(letters) + observed('c') + element()[0] + character().code
    return if (sum == 97 * 5 + 98 * 3 + 99) "OK" else "$sum"
}
