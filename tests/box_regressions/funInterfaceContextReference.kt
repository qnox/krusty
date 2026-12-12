// FIX_KOTLINC_DEFECTS: WasmFusedFunInterfaceReferenceIgnoresContexts
// LANGUAGE: +ContextParameters +CallableReferencesToContextual

fun interface Named {
    fun name(): String
}

fun named(f: Named): Named = f

context(prefix: String)
fun prefixed(): String = prefix + "!"

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val id: Int)

context(tag: Tag)
fun tagged(): String = "T${tag.id}"

fun box(): String {
    val p1: Named = context("A") { named(::prefixed) }
    val p2: Named = context("A") { named(::prefixed) }
    val p3: Named = context("B") { named(::prefixed) }
    if (p1.name() != "A!") return "FAIL context ${p1.name()}"
    if (p1 != p2) return "FAIL equal contexts compare unequal"
    if (p3.name() != "B!") return "FAIL context ${p3.name()}"
    if (p1 == p3) return "FAIL different contexts compare equal"
    if (p1.hashCode() != p2.hashCode()) return "FAIL equal contexts hash differently"
    val t1: Named = context(Tag(1)) { named(::tagged) }
    val t2: Named = context(Tag(1)) {
        val stored = ::tagged
        named(stored)
    }
    val t3: Named = context(Tag(2)) { named(::tagged) }
    if (t1.name() != "T1") return "FAIL value context ${t1.name()}"
    if (t1 != t2) return "FAIL fused value context differs from stored"
    if (t1.hashCode() != t2.hashCode()) return "FAIL fused value context hashes differ"
    if (t1 == t3) return "FAIL different value contexts compare equal"
    return "OK"
}
