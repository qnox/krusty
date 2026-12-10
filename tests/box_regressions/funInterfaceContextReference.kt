// FIX_KOTLINC_DEFECTS: WasmFusedFunInterfaceReferenceIgnoresContexts
// LANGUAGE: +ContextParameters +CallableReferencesToContextual

fun interface Named {
    fun name(): String
}

fun named(f: Named): Named = f

context(prefix: String)
fun prefixed(): String = prefix + "!"

fun box(): String {
    val p1: Named = context("A") { named(::prefixed) }
    val p2: Named = context("A") { named(::prefixed) }
    val p3: Named = context("B") { named(::prefixed) }
    if (p1.name() != "A!") return "FAIL context ${p1.name()}"
    if (p1 != p2) return "FAIL equal contexts compare unequal"
    if (p3.name() != "B!") return "FAIL context ${p3.name()}"
    if (p1 == p3) return "FAIL different contexts compare equal"
    if (p1.hashCode() != p2.hashCode()) return "FAIL equal contexts hash differently"
    return "OK"
}
