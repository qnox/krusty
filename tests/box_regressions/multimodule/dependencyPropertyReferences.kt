// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

val Any.tag: String
    get() = "T" + (this is String)

var counter = 0
    get() = field + 1
    set(value) {
        field = value * 2
    }

var <T> MutableList<T>.head: T
    get() = this[0]
    set(value) {
        this[0] = value
    }

class Box(val label: String) {
    var count = 0
        set(value) {
            field = value + 10
        }
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    val tagged = "x"::tag
    if (tagged.name != "tag") return "Fail tag name: ${tagged.name}"
    if (tagged.get() != "Ttrue") return "Fail bound extension: ${tagged.get()}"
    val unbound = Any::tag
    if (unbound.get(1) != "Tfalse") return "Fail unbound extension: ${unbound.get(1)}"

    val top = ::counter
    top.set(3)
    if (top.get() != 7) return "Fail top-level: ${top.get()}"

    val box = Box("b")
    val count = box::count
    count.set(1)
    if (count.get() != 11) return "Fail member: ${count.get()}"
    val label = Box::label
    if (label.get(box) != "b") return "Fail unbound member: ${label.get(box)}"

    val items = mutableListOf("a", "b")
    val head = items::head
    if (head.get() != "a") return "Fail generic read: ${head.get()}"
    head.set("c")
    if (items[0] != "c" || head.get() != "c") return "Fail generic write: $items"
    val numbers = mutableListOf(1, 2)
    val unboundHead = MutableList<Int>::head
    unboundHead.set(numbers, 9)
    if (unboundHead.get(numbers) != 9) return "Fail generic unbound: $numbers"
    return "OK"
}
