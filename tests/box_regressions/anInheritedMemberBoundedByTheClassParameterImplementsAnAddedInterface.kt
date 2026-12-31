// A member whose type parameters are bounded by its class's, inherited from a superclass that
// delegates it, implements the member of an added interface at the superclass's argument.

interface Source<E> {
    val <T : E> T.same: T
    var <T : E> List<T>.first: T
    fun <T : E, U : T> kept(first: T, second: U): T
}

class Texts : Source<CharSequence> {
    override val <T : CharSequence> T.same: T get() = this
    override var <T : CharSequence> List<T>.first: T
        get() = this[0]
        set(value) { stored = value }
    override fun <T : CharSequence, U : T> kept(first: T, second: U): T = second
}

var stored: CharSequence = ""

open class Same<A>(source: Source<A>) : Source<A> by source

interface Kept<X> {
    val <V : X> V.same: V
    var <V : X> List<V>.first: V
    fun <V : X, W : V> kept(first: V, second: W): V
}

class Added(source: Source<CharSequence>) : Same<CharSequence>(source), Kept<CharSequence>

fun <X> read(kept: Kept<X>, value: X): X = with(kept) { kept(value.same, listOf(value).first) }

fun box(): String {
    val kept: Kept<CharSequence> = Added(Texts())
    if (read(kept, "a") != "a") return "read"
    with(kept) { listOf("a").first = "b" }
    if (stored != "b") return "set"
    return with(kept) { kept("x", "OK".same) }
}
