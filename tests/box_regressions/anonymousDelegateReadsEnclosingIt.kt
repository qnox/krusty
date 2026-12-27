// A delegate expression of an anonymous object reads the enclosing `it` inside a lambda that
// declares no parameter of its own, so the object captures it.
interface I {
    fun value(): String
}

class Impl(val text: String) : I {
    override fun value() = text
}

fun make(block: () -> I): I = block()

fun wrap(it: I): I = object : I by make({ it }) {}

fun fromLambda(source: I): I = source.let { object : I by make({ it }) {} }

fun box(): String = wrap(Impl("O")).value() + fromLambda(Impl("K")).value()
