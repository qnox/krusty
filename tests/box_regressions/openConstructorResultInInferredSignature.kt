class S(val id: String)
class L<E>(var held: Any? = null)

fun <T, C : MutableCollection<T>> collect(item: T, into: C): C {
    into.add(item)
    return into
}

fun <T> keep(item: T, into: L<T>): L<T> {
    into.held = item
    return into
}

// A constructor call with nothing to solve its variable is an open result of its enclosing
// call, in a declaration that has no written type as well as in a body.
val collected = collect(S("a"), ArrayDeque())
val kept = keep(S("b"), L())
fun collectedByFunction() = collect(S("c"), ArrayDeque())
fun keptByFunction() = keep(S("d"), L())

class Index(servers: List<S>) {
    val ids = servers.mapTo(ArrayDeque()) { it.id }
}

fun box(): String {
    val a: ArrayDeque<S> = collected
    val b: L<S> = kept
    val c: ArrayDeque<S> = collectedByFunction()
    val d: L<S> = keptByFunction()
    if (a.single().id != "a") return "collected"
    if ((b.held as S).id != "b") return "kept"
    if (c.single().id != "c") return "collectedByFunction"
    if ((d.held as S).id != "d") return "keptByFunction"
    val ids: ArrayDeque<String> = Index(listOf(S("e"))).ids
    if (ids.single() != "e") return "mapTo"
    return "OK"
}
