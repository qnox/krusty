// An enum entry's `init` block declares a local function that reads an initialized property, then
// assigns two properties that were declared without an initializer.
enum class Stage {
    FINAL {
        val head = "O"
        val full: String
        val length: Int

        init {
            fun withTail(tail: String) = head + tail
            full = withTail("K")
            length = full.length
        }

        override val label = if (length == 2) full else "Fail length: $length"
    };

    abstract val label: String
}

fun box(): String = Stage.FINAL.label
