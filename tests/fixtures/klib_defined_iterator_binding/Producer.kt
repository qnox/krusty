package fixture.iteratorloop

class Cursor(private val end: Int) {
    private var current = 0

    operator fun hasNext(): Boolean = current < end
    operator fun next(): Int {
        current += 1
        return current
    }
}

class Numbers(private val end: Int) {
    operator fun iterator(): Cursor = Cursor(end)
}

fun read(end: Int): Int {
    var count = 0
    var digits = 0
    for (element in Numbers(end)) {
        count += 1
        if (element == 2) continue
        if (element == 5) break
        digits = digits * 10 + element
    }
    return digits * 10 + count
}

class ExtensionCursor(val cursor: Cursor)

operator fun ExtensionCursor.iterator(): ExtensionCursor = this
operator fun ExtensionCursor.hasNext(): Boolean = cursor.hasNext()
operator fun ExtensionCursor.next(): Int = cursor.next()

fun readWithExtension(end: Int): Int {
    var digits = 0
    for (element in ExtensionCursor(Cursor(end))) {
        digits = digits * 10 + element
    }
    return digits
}
