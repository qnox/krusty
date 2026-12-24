class Adapter(val key: String)

fun <X> pairOf(block: () -> X): Pair<X?, Int> = Pair(block(), 1)
fun <X> listOfResult(block: () -> X): List<X?> = listOf(block())

inline fun <X> ignoreDisposal(block: () -> X): X? = block()

fun <T> runSafely(block: () -> T): T? = block()

class Manager(private val parent: Manager?, private val present: Boolean) {
    private fun lookup(key: String): Adapter? = if (present) Adapter(key) else null

    // The expected `Adapter?` bounds the result variable from above; the lambda's own `Adapter?`
    // is what the variable is.
    fun viaElvis(key: String): Adapter? =
        ignoreDisposal { lookup(key) } ?: parent?.viaElvis(key)

    fun viaReturn(key: String): Adapter? {
        return ignoreDisposal { lookup(key) } ?: parent?.viaReturn(key)
    }

    fun viaPair(key: String): Pair<Adapter?, Int> {
        val pair: Pair<Adapter?, Int> = pairOf { lookup(key) }
        return pair
    }

    fun viaList(key: String): List<Adapter?> {
        val list: List<Adapter?> = listOfResult { lookup(key) }
        return list
    }

    fun viaDeclaration(key: String): Adapter? {
        val found: Adapter? = runSafely { lookup(key) }
        return found
    }
}

fun box(): String {
    if (!gateWorks()) return "pass with value"
    val chain = Manager(Manager(null, true), false)
    if (chain.viaElvis("a")?.key != "a") return "elvis"
    if (chain.viaReturn("b")?.key != "b") return "return"
    if (chain.viaDeclaration("c") != null) return "declaration"
    if (Manager(null, true).viaDeclaration("d")?.key != "d") return "present"
    if (chain.viaPair("e").first != null) return "pair"
    if (Manager(null, true).viaPair("f").first?.key != "f") return "pair present"
    if (Manager(null, true).viaList("g")[0]?.key != "g") return "list"
    return "OK"
}

class Gate {
    inline fun <T> pass(value: T, action: () -> T?): T? = if (value == null) null else action()
    fun choose(stop: Boolean): String? = pass("OK") {
        if (stop) return null
        "OK"
    }
}

fun gateWorks(): Boolean = Gate().choose(true) == null && Gate().choose(false) == "OK"
