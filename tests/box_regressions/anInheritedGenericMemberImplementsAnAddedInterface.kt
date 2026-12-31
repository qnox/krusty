// A generic member a class inherits from a superclass that delegates it implements the member of
// an added interface, whatever either declaration calls its type parameters.

interface Echo {
    fun <T> echo(value: T): T
    fun <K, V : List<K>> kept(first: K, rest: V): V
    val <T> List<T>.head: T
}

class Echoing : Echo {
    override fun <T> echo(value: T): T = value
    override fun <K, V : List<K>> kept(first: K, rest: V): V = rest
    override val <T> List<T>.head: T get() = this[0]
}

interface Answer {
    fun <U> echo(value: U): U
    fun <A, B : List<A>> kept(first: A, rest: B): Collection<A>
    val <U> List<U>.head: U
}

open class Forwarding(echo: Echo) : Echo by echo

class Both(echo: Echo) : Forwarding(echo), Answer

fun box(): String {
    val answer: Answer = Both(Echoing())
    if (answer.echo(3) + 1 != 4 || answer.echo("x") != "x") return "echo"
    if (answer.kept(1, listOf(1, 2)).size != 2) return "kept"
    return with(answer) { listOf("OK").head }
}
