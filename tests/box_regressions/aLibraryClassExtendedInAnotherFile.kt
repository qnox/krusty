// A class of another file extends a library class whose layout only the program's own classes ask
// for, and a call reaches its members through that layout.

// FILE: parents.kt
import kotlin.random.Random

class Loaded(private val answer: Int) : Random() {
    override fun nextBits(bitCount: Int): Int = answer + bitCount
}
// FILE: main.kt
fun box(): String {
    val dice = Loaded(4)
    return if (dice.nextBits(3) == 7) "OK" else "Fail"
}
