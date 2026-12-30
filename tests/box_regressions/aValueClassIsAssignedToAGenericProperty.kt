// A property typed by its class's type parameter, or by a supertype, stores a value class as the
// object it is, however the assignment reaches it.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val value: Int) {
    operator fun plus(other: Meters): Meters = Meters(value + other.value)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Maybe(val text: String?)

open class Cell<E>(open var content: E) {
    var other: Any? = null
    var count: Comparable<*>? = null
}

class Loud(first: Meters) : Cell<Meters>(first) {
    var writes = 0
    override var content: Meters
        get() = super.content
        set(value) {
            writes += value.value
            super.content = value
        }
}

interface Slot<E> {
    var held: E
}

class LabelSlot(override var held: Label) : Slot<Label>

var <E> Cell<E>.renamed: E
    get() = content
    set(value) {
        content = value
    }

fun <E> assign(cell: Cell<E>, value: E) {
    cell.content = value
}

fun box(): String {
    val cell = Cell(Meters(1))
    cell.content = Meters(3)
    if (cell.content != Meters(3)) return "plain: ${cell.content}"
    cell.content += Meters(4)
    if (cell.content != Meters(7)) return "compound: ${cell.content}"
    val maybeCell: Cell<Meters>? = cell
    maybeCell?.content = Meters(8)
    if (cell.content.value != 8) return "safe: ${cell.content}"
    cell.renamed = Meters(9)
    if (cell.renamed != Meters(9)) return "extension: ${cell.renamed}"
    assign(cell, Meters(10))
    if (cell.content != Meters(10)) return "generic: ${cell.content}"
    cell.other = Meters(11)
    if (cell.other != Meters(11)) return "any: ${cell.other}"
    cell.count = 3u
    if (cell.count != 3u) return "comparable: ${cell.count}"

    val loud = Loud(Meters(1))
    val loudCell: Cell<Meters> = loud
    loudCell.content = Meters(5)
    if (loudCell.content != Meters(5) || loud.writes != 5) return "override: ${loud.writes}"

    val nullable = Cell<Meters?>(null)
    nullable.content = Meters(2)
    if (nullable.content != Meters(2)) return "nullable: ${nullable.content}"
    nullable.content = null
    if (nullable.content != null) return "null: ${nullable.content}"

    val labels = Cell(Label("a"))
    labels.content = Label("b")
    if (labels.content.text != "b") return "label: ${labels.content}"
    val slot: Slot<Label> = LabelSlot(Label("c"))
    slot.held = Label("d")
    if (slot.held != Label("d")) return "slot: ${slot.held}"
    val texts = Cell(Maybe("e"))
    texts.content = Maybe(null)
    if (texts.content.text != null) return "maybe: ${texts.content}"

    val block: Cell<Meters>.() -> Unit = { content = Meters(12) }
    cell.block()
    return if (cell.content == Meters(12)) "OK" else "lambda: ${cell.content}"
}
