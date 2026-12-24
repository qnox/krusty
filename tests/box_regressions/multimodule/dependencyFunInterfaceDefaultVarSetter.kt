// WITH_STDLIB
// A lambda converted to a fun interface a dependency declares inherits the dependency's concrete
// `var`: both its getter and its setter run the dependency's default bodies, whichever module
// reads or writes the property.
// MODULE: lib
// FILE: Library.kt
package fixture

class Slot {
    var value: String = "init"
}

interface Holder {
    val slot: Slot
    var text: String
        get() = slot.value
        set(value) {
            slot.value = value + "?"
        }
}

fun interface Mutable : Holder {
    fun run(): String
    override val slot: Slot get() = shared
}

val shared = Slot()

fun writeText(holder: Mutable, value: String) {
    holder.text = value
}

fun readText(holder: Mutable): String = holder.text

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val holder = Mutable { "run" }
    if (holder.text != "init") return "FAIL initial: " + holder.text
    writeText(holder, "a")
    if (readText(holder) != "a?") return "FAIL library setter: " + readText(holder)
    holder.text = "b"
    if (holder.text != "b?") return "FAIL consumer setter: " + holder.text
    if (shared.value != "b?") return "FAIL setter body: " + shared.value
    return "OK"
}
