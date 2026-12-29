// LANGUAGE: +ContextParameters
// A context parameter takes only a value of its type, type arguments included.
class Slot<T>(val value: T)

context(slot: Slot<String>)
fun exact(): String = slot.value

context(c: C)
fun <C : Slot<String>> bounded(): String = c.value

// For a generic callee the arguments say what the value has to be, so the nearer value of the
// same classifier but another type argument is passed over.
context(slot: Slot<T>)
fun <T> generic(x: T): String = "" + slot.value + x

class Me {
    context(slot: Slot<T>)
    fun <T> generic(x: T): String = "" + slot.value + x
}

fun calls(): String {
    context(slot: Slot<T>)
    fun <T> local(x: T): String = "" + slot.value + x

    val top = context(Slot(1)) { context(Slot("a")) { generic(2) } }
    val other = context(Slot("a")) { context(Slot(1)) { generic("b") } }
    val member = context(Slot(1)) { context(Slot("a")) { Me().generic(3) } }
    val inner = context(Slot(1)) { context(Slot("a")) { local(4) } }
    return top + other + member + inner
}

fun box(): String = context(Slot("O")) {
    context(Slot(1)) {
        val first = exact()
        val second = bounded()
        val generic = calls()
        if (first + second + generic == "OO12ab1314") "OK" else first + second + generic
    }
}
