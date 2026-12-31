// A local class inside a local function names the enclosing function's type parameter in its
// supertype, and a local function bounds its own type parameter by the enclosing one.
interface Slot<V> {
    fun keep(value: V): V = value
}

fun <E> throughLocalClass(item: E): E {
    fun relay(inner: E): E {
        class Holder : Slot<E>

        return Holder().keep(inner)
    }

    return relay(item)
}

fun <E> throughBoundedLocal(item: E): E {
    fun <N : E> widen(value: N): E = value

    return widen(item)
}

fun <E : CharSequence> lengthThroughBoundedLocal(item: E): Int {
    fun <N : E> measure(value: N) = value.length

    return measure(item)
}

fun box(): String {
    if (lengthThroughBoundedLocal("four") != 4) return "Fail length"
    return throughLocalClass("O") + throughBoundedLocal("K")
}
