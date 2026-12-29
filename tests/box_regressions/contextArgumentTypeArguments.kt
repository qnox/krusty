// LANGUAGE: +ContextParameters
// A context parameter takes only a value of its type, type arguments included.
class Slot<T>(val value: T)

context(slot: Slot<String>)
fun exact(): String = slot.value

context(c: C)
fun <C : Slot<String>> bounded(): String = c.value

fun box(): String = context(Slot("O")) {
    context(Slot(1)) {
        val first = exact()
        val second = bounded()
        if (first + second == "OO") "OK" else first + second
    }
}
