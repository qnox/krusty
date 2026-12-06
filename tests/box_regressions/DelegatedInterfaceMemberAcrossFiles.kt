// A class delegates an interface whose member returns a typealias, and a concrete object of
// that class lives in another file. The alias resolves, so the object implements the member.
// FILE: store.kt
interface Store {
    fun get(name: String): Hash?
}

typealias Hash = Int

abstract class Bridge(val store: Store) : Store by store

class Memory(private val value: Int) : Store {
    override fun get(name: String): Hash? = value
}

// FILE: impl.kt
object Impl : Bridge(Memory(7))

fun box(): String {
    val found = Impl.get("key")
    if (found == 7) return "OK"
    return "FAIL"
}
