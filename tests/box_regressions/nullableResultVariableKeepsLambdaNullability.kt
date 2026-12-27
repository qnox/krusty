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
    if (!pickWorks()) return "pick"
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

// A second function-typed parameter is lambda evidence for the same variable: the first lambda's
// non-null result and the second's nullable one are lower bounds of one solution, and the
// expected `String?` bounds it from above, exactly as for a single lambda.
inline fun <T> pick(first: () -> T, second: () -> T?): T? = second() ?: first()

fun lookup(present: Boolean): String? = if (present) "p" else null

fun viaPick(present: Boolean): String? = pick({ "first" }, { lookup(present) })

fun viaPickNullableFirst(present: Boolean): String? = pick({ lookup(present) }, { lookup(present) })

fun viaPickDeclared(present: Boolean): String? {
    val found: String? = pick({ "first" }, { lookup(present) })
    return found
}

fun viaPickStop(stop: Boolean): String? = pick({ "first" }) {
    if (stop) return null
    "second"
}

fun pickWorks(): Boolean =
    viaPick(true) == "p" && viaPick(false) == "first" && viaPickNullableFirst(false) == null &&
        viaPickDeclared(false) == "first" && viaPickStop(true) == null && viaPickStop(false) == "second"
