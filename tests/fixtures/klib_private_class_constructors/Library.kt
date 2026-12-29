package fixture

open class Base(val tag: String) {
    open fun describe(): String = tag
    open fun label(): String = tag
}

fun decorate(text: String): String = text

// A class private to its file, as the serialization JSON decoders are: its constructor and members
// carry file-private identities, and it extends a public class of the library.
private sealed class Mid(tag: String) : Base(tag) {
    abstract fun current(): String
    override fun describe(): String = decorate(current())
}

private class Leaf : Mid("leaf") {
    override fun current(): String = "current"
}

fun leafDescription(): String = Leaf().describe()

// A member the private classes between the caller and the declaration never override.
fun leafLabel(): String = Leaf().label()
