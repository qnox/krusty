package fixture

// Value classes a library keeps private to its file: the library's bodies wrap, unwrap and call
// members of them, hold them in fields of a public class, and pass them on.
OPTIONAL_JVM_INLINE_ANNOTATION
private value class Meters(val amount: Int) {
    fun doubled(): Meters = Meters(amount * 2)

    val negated: Int get() = -amount
}

OPTIONAL_JVM_INLINE_ANNOTATION
private value class Label(val text: String)

// An initializer block runs whenever the class is constructed, and sees the constructed value.
OPTIONAL_JVM_INLINE_ANNOTATION
private value class Positive(val amount: Int) {
    init {
        if (amount <= 0) throw IllegalArgumentException("not positive")
    }
}

private class Holder(val distance: Meters) {
    fun total(other: Meters): Int = distance.amount + other.amount
}

private fun describe(label: Label): String = "label " + label.text

class Cursor(start: Int) {
    private var slot = Meters(start)
    private val origin: Meters = Meters(start)

    fun advance(): Int {
        slot = slot.doubled()
        return slot.amount + origin.amount
    }
}

fun grow(amount: Int): Int = Meters(amount).doubled().amount

fun negate(amount: Int): Int = Meters(amount).negated

fun hold(first: Int, second: Int): Int = Holder(Meters(first)).total(Meters(second))

fun name(text: String): String = describe(Label(text))

fun positive(amount: Int): Int = try {
    Positive(amount).amount
} catch (e: IllegalArgumentException) {
    -1
}

fun same(amount: Int): Boolean = Meters(amount) == Meters(amount) && Meters(amount) != Meters(amount + 1)

fun text(amount: Int): String = Meters(amount).toString()

fun box(): String {
    if (grow(4) != 8) return "grow"
    if (negate(3) != -3) return "negate"
    if (hold(2, 5) != 7) return "hold"
    if (name("k") != "label k") return "name"
    if (positive(5) != 5) return "positive"
    if (positive(-5) != -1) return "init skipped"
    if (!same(6)) return "same"
    if (text(9) != "Meters(amount=9)") return "text " + text(9)
    val cursor = Cursor(10)
    if (cursor.advance() != 30) return "cursor"
    if (cursor.advance() != 50) return "cursor again"
    return "OK"
}
