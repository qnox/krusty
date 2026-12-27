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

// The delegate's captures are the constructor's first, before what the body reads.
fun <T : I> delegateFirst(t: T, suffix: String): I = object : I by t {
    val kept = suffix
}

fun box(): String {
    val result = wrap(Impl("O")).value() + fromLambda(Impl("K")).value()
    return delegateFirst(Impl(result), "unused").value()
}
