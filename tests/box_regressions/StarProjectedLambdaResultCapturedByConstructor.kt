interface Output<T>

class Call<T : Output<*>>(val value: T)

class Unchecked<T : Output<*>>(val name: String, val resolve: () -> Call<T>?)

class Text(val text: String) : Output<String>

private val STORED: Call<*>? = Call(Text("x"))

private fun resolveStored(): Call<*>? = STORED

interface Context {
    fun resolveUnchecked(name: String): Unchecked<*>
}

class Impl : Context {
    override fun resolveUnchecked(name: String): Unchecked<*> = Unchecked(name) { resolveStored() }

    fun inferred() = Unchecked("inferred") { resolveStored() }
}

fun <T : Output<*>> checked(name: String, resolve: () -> Call<T>?) = Unchecked(name, resolve)

class Holder<T>

fun <T> make(transform: (T) -> T): Holder<T> = Holder()

fun box(): String {
    val projected: Holder<out String> = make { it.uppercase() }
    if (projected == null) return "projected"

    val impl = Impl()
    if (impl.resolveUnchecked("a").resolve() == null) return "declared"
    if (impl.inferred().resolve() == null) return "inferred"
    val viaCall: Unchecked<*> = checked("c") { resolveStored() }
    if (viaCall.resolve() == null) return "call"
    return "OK"
}
