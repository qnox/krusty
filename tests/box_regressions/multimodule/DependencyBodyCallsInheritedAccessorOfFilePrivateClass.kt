// A library body reads, from a lambda, a property that an inner class of a private class inherits
// from a base class private to the file, whose own supertype comes from another library. kotlinc
// serializes the call under the identity the accessor would have in a public subclass, which no
// function declares: it is the fake override of the base class's accessor, on every lane (on
// Native and Wasm the bodies are lowered from the library's KLIB).
// MODULE: base
interface Releasable {
    fun release(): String
}

// MODULE: lib(base)
interface Reader {
    fun idOf(id: Int): Int
}

private abstract class Handle(val id: Int) : Releasable

private class Registry(private val offset: Int) : Reader {
    private inner class Entry(id: Int) : Handle(id + offset) {
        override fun release(): String = "released"
    }

    override fun idOf(id: Int): Int {
        val entry = Entry(id)
        return run { entry.id }
    }
}

fun reader(): Reader = Registry(1)

// MODULE: main(lib, base)
fun box(): String {
    val read = reader().idOf(7)
    return if (read == 8) "OK" else "$read"
}
