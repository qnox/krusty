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

interface J {
    fun size(): Int
}

class Sized(val n: Int) : J {
    override fun size() = n
}

abstract class Base(val e: String)

// Several delegates keep their source order, and all come before the body's reads.
fun twoDelegates(t: I, j: J, d: Int): Any = object : J by j, I by t {
    val z = d
}

class K(val f: I) {
    fun m(d: Int): I = object : I by f {
        val z = d
    }
}

// A superclass argument comes first, then the delegate, then the body.
fun superThenDelegate(e: String, t: I, d: Int): I = object : Base(e), I by t {
    val z = d
}

fun box(): String {
    val both = twoDelegates(Impl("O"), Sized(1), 2) as I
    val member = K(both).m(3)
    if (superThenDelegate("e", member, 4).value() != "O") return "fail"
    val result = wrap(Impl("O")).value() + fromLambda(Impl("K")).value()
    return delegateFirst(Impl(result), "unused").value()
}
