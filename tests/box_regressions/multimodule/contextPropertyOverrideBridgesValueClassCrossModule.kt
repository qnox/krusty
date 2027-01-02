// LANGUAGE: +ContextParameters

// MODULE: lib
// FILE: Lib.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int)

abstract class Slots {
    context(unit: Int)
    abstract var slot: Id
}

// MODULE: main(lib)
// FILE: main.kt
class IdSlots : Slots() {
    private var stored: Id = Id(1)

    context(unit: Int)
    override var slot: Id
        get() = Id(stored.raw + unit)
        set(value) {
            stored = Id(value.raw + unit)
        }
}

context(unit: Int)
fun Slots.writeAndRead(next: Id): Id {
    val first = slot
    slot = next
    return Id(first.raw + slot.raw)
}

fun box(): String {
    val slots: Slots = IdSlots()
    val sum = context(4) { slots.writeAndRead(Id(10)) }
    return if (sum.raw == 23) "OK" else "fail:${sum.raw}"
}
