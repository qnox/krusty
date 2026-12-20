// A library function returns an object literal that reads a private property delegated to `lazy`:
// the delegate reads the property through a reference to it, on every lane (on Native and Wasm the
// bodies are lowered from the library's KLIB).
// MODULE: lib
interface Described {
    val name: String

    fun describe(): String
}

private fun defer(deferred: () -> Described): Described = object : Described {
    private val original by lazy(deferred)

    override val name: String
        get() = original.name

    override fun describe(): String = original.describe()
}

private class Real : Described {
    override val name: String = "real"

    override fun describe(): String = "described " + name
}

fun deferredDescription(): Described = defer { Real() }

// MODULE: main(lib)
fun box(): String {
    val description = deferredDescription()
    if (description.name != "real") return description.name
    return if (description.describe() == "described real") "OK" else description.describe()
}
