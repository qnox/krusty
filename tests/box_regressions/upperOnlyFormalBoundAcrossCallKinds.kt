interface Plant
interface Collecting<A>
interface CPlant<A> : Plant, Collecting<A>
class Creator<A, C : Collecting<A>>

// `C` has only the upper constraint of `g`'s receiver while `f` is postponed: its own bound
// `Collecting<A>` intersects with `Plant` instead of being violated by it, whatever the call kind.
class Holder {
    fun <A, C : Collecting<A>> member(f: () -> Creator<A, C>, g: C.() -> Unit): Int = 1
}

fun <A, C : Collecting<A>> Holder.extension(f: () -> Creator<A, C>, g: C.() -> Unit): Int = 2

fun <A, C : Collecting<A>> topLevel(f: () -> Creator<A, C>, g: C.() -> Unit): Int = 3

fun <A> viaMember(g: Plant.() -> Unit) = Holder().member({ null as Creator<A, CPlant<A>> }, g)

fun <A> viaExtension(g: Plant.() -> Unit) = Holder().extension({ null as Creator<A, CPlant<A>> }, g)

fun <A> viaTopLevel(g: Plant.() -> Unit) = topLevel({ null as Creator<A, CPlant<A>> }, g)

fun box(): String {
    if (viaMember<String> {} != 1) return "fail member"
    if (viaExtension<String> {} != 2) return "fail extension"
    if (viaTopLevel<String> {} != 3) return "fail top-level"
    return "OK"
}
