// LANGUAGE: +ContextParameters
// A generic member property with a context parameter, read and written with a value class from
// files of the same module that come before and after the declaring file.
// FILE: aEarlierUse.kt
fun earlierUse(slot: Slot<Id>): String {
    with(2) {
        slot.value = Id(5)
        if (slot.stored != Id(5)) return "earlier setter: ${slot.stored}"
        if (slot.value != Id(5)) return "earlier getter: ${slot.value}"
    }
    return "OK"
}

// FILE: declarations.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int)

class Slot<T>(var stored: T) {
    context(unit: Int)
    var value: T
        get() = stored
        set(next) { stored = next }
}

// FILE: zLaterUse.kt
fun laterUse(slot: Slot<Id>): String {
    with(3) {
        slot.value = Id(7)
        if (slot.stored != Id(7)) return "later setter: ${slot.stored}"
        if (slot.value != Id(7)) return "later getter: ${slot.value}"
    }
    return "OK"
}

fun box(): String {
    val slot = Slot(Id(1))
    val earlier = earlierUse(slot)
    if (earlier != "OK") return earlier
    return laterUse(slot)
}
