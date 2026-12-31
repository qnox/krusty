// WITH_STDLIB
interface Read {
    val cell: CharSequence
}

interface Write {
    var cell: String
}

abstract class Cell : Read, Write

class C : Cell() {
    override var cell = "x"
}

fun box(): String {
    val c: Cell = C()
    c.cell = "four"
    with(c) { cell += "!" }
    return if (c.cell.length == 5) "OK" else c.cell
}
