package fixture

class Slot {
    var value: Int = 1
    var label: String? = null
}

open class Base {
    open var count: Int = 0
}

class Derived : Base() {
    override var count: Int = 5
        set(next) {
            field = next + 1
        }
}

internal class Composition(initial: () -> Int) {
    var content: () -> Int = initial
        private set

    internal var calls = 0

    fun replace(next: () -> Int): Int {
        content = next
        calls = calls + 1
        return content() + calls - 1
    }
}

fun content(): Int {
    val composition = Composition { 1 }
    return composition.replace { 20 }
}

fun fill(slot: Slot, value: Int, label: String?) {
    slot.value = value
    slot.label = label
}

fun bump(base: Base, count: Int) {
    base.count = count
}

fun box(): String {
    val slot = Slot()
    fill(slot, 7, "x")
    if (slot.value != 7 || slot.label != "x") return "fill"
    val derived = Derived()
    bump(derived, 3)
    if (derived.count != 4) return "bump ${derived.count}"
    if (content() != 20) return "internal"
    return "OK"
}
