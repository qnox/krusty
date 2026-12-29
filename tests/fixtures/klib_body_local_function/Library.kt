package fixture

private fun hidden(text: String): String = text

// A function local to a body, and one local to a lambda: declared by no structure of the library.
fun describe(text: String): String {
    fun inner(part: String): String = hidden(part)
    val twice = { value: String ->
        fun again(piece: String): String = inner(piece)
        again(value)
    }
    return inner(text) + twice(text)
}
