// An anonymous object in a property initializer of a local class extends that class's inner class
// and passes another property of the local class to the inner constructor.
fun box(): String {
    class Shelf {
        val size = 2

        open inner class Label(val text: String) {
            open fun render() = "Fail: the base label rendered"

            fun shelfSize(): Int = size
        }

        val title = "OK"

        val printed = object : Label(title) {
            override fun render() = if (shelfSize() == 2) text else "Fail size: ${shelfSize()}"
        }
    }

    return Shelf().printed.render()
}
