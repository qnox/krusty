// A member whose own type parameters are bounded by its interface's is delegated at the argument
// the class gives the interface: the bounds and every type the member spells follow it.

interface Source<E> {
    val <T : E> T.same: T
    var <T : E> List<T>.first: T
    fun <T : E, U : T> kept(first: T, second: U): T
}

class Texts : Source<CharSequence> {
    var stored: CharSequence = ""
    override val <T : CharSequence> T.same: T get() = this
    override var <T : CharSequence> List<T>.first: T
        get() = this[0]
        set(value) { stored = value }
    override fun <T : CharSequence, U : T> kept(first: T, second: U): T = second
}

class Direct(source: Source<CharSequence>) : Source<CharSequence> by source

open class Same<A>(source: Source<A>) : Source<A> by source

class Applied(source: Source<CharSequence>) : Same<CharSequence>(source)

fun <X> read(source: Source<X>, value: X): X = with(source) { kept(value.same, listOf(value).first) }

fun box(): String {
    if (read(Direct(Texts()), "a") != "a" || read(Applied(Texts()), "b") != "b") return "read"
    val direct = Direct(Texts())
    if (direct.kept("a", "b").length != 1 || with(direct) { "abc".same.length } != 3) return "direct"
    val texts = Texts()
    with(Direct(texts)) { listOf("a").first = "c" }
    if (texts.stored != "c") return "set"
    return with(Applied(texts)) { kept("x", "OK".same) }
}
