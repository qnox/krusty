// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

internal val Any.label: String
    get() = "L" + (this is Node)

class Node {
    override fun toString(): String = "${this::label}@" + label

    fun read(): String = this::label.get()

    fun name(): String = this::label.name
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.*

fun box(): String {
    val node = Node()
    if (node.toString() != "property label (Kotlin reflection is not available)@Ltrue") {
        return "Fail toString: $node"
    }
    if (node.read() != "Ltrue") return "Fail get: ${node.read()}"
    if (node.name() != "label") return "Fail name: ${node.name()}"
    return "OK"
}
