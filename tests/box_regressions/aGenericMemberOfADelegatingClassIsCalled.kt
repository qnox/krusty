// A generic member called through a class that delegates it takes the type arguments of the
// declaration the call selected: the delegated interface's, one of the library, or one of an
// interface a subclass adds, whatever each calls its type parameters.

import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext

interface Echo {
    fun <T> echo(value: T): T
    fun <K, V> paired(first: K, second: V): Pair<K, V>
    val <T> List<T>.head: T
}

class Echoing : Echo {
    override fun <T> echo(value: T): T = value
    override fun <K, V> paired(first: K, second: V): Pair<K, V> = Pair(first, second)
    override val <T> List<T>.head: T get() = this[0]
}

interface Answer {
    fun <U> echo(value: U): U
    fun <A, B> paired(first: A, second: B): Pair<A, B>
    val <U> List<U>.head: U
}

open class Forwarding(echo: Echo) : Echo by echo

class Both(echo: Echo) : Forwarding(echo), Answer

class Context(context: CoroutineContext) : CoroutineContext by context

fun box(): String {
    val forwarding = Forwarding(Echoing())
    if (forwarding.echo(3) + 1 != 4 || forwarding.paired("a", 2).second != 2) return "forwarding"
    val both = Both(Echoing())
    if (both.echo(3) + 1 != 4 || both.echo("x") != "x") return "echo"
    if (both.paired(1, "b") != Pair(1, "b")) return "paired"
    if (with(both) { listOf(5).head } != 5) return "head"
    val folded = Context(EmptyCoroutineContext).fold(1) { count, _ -> count + 1 }
    if (folded + 1 != 2) return "fold"
    return Context(EmptyCoroutineContext).fold("OK") { text, _ -> text + "!" }
}
