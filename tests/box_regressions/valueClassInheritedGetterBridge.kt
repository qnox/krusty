// A generic property implemented by a value class getter the class only inherits, from a superclass
// or an interface default. The erased bridge calls the getter by its mangled name.

interface Named<T> {
    val p: T
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val n: Int)

interface Unsigned : Named<UInt> {
    override val p get() = 5u
}

class FromInterface : Unsigned

open class Stored {
    val p: UInt = 6u
}

class FromStored : Stored(), Named<UInt>

open class Computed {
    open val p: V get() = V(8)
}

class FromComputed : Computed(), Named<V>

interface Root<T> : Named<T>

interface Middle : Root<V> {
    override val p get() = V(3)
}

interface Low : Middle

class FromDistantInterface : Low

class Impl : Named<V> {
    override val p get() = V(8)
}

class DelegatedNew : Named<V> by Impl()

class DelegatedParam(c: Named<V>) : Named<V> by c

interface NamedV : Named<V>

class ImplSub : NamedV {
    override val p get() = V(9)
}

class DelegatedSub : NamedV by ImplSub()

abstract class AbstractDelegated : Named<V> by Impl()

class ConcreteDelegated : AbstractDelegated()

fun <T> read(named: Named<T>): T = named.p

fun box(): String {
    val got = "${read(FromInterface())} ${read(FromStored())} ${read(FromComputed())} " +
        "${read(FromDistantInterface())} ${read(DelegatedNew())} ${read(DelegatedParam(Impl()))} " +
        "${read(DelegatedSub())} ${read(ConcreteDelegated())}"
    return if (got == "5 6 V(n=8) V(n=3) V(n=8) V(n=8) V(n=9) V(n=8)") "OK" else got
}
