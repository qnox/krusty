// A class that forwards an interface member to a delegate declares that member itself, with the
// supertype's type arguments applied, and a call on the class names that declaration: `next()String`,
// not the interface's erased `next()Object`.
interface Source<T> {
    fun next(): T
}

class Delegating(source: Source<String>) : Source<String> by source

object Letter : Source<String> {
    override fun next(): String = "O"
}

fun box(): String {
    val delegating = Delegating(Letter)
    return delegating.next() + "K"
}
