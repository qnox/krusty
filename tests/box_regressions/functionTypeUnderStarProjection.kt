// A function type is `FunctionN<in P…, out R>`, so a star in a parameter slot admits only
// `Nothing`: `(Int) -> Labeled<Int>?` is a `(*) -> Labeled<*>?`, also behind a typealias and
// inside a covariant container.
class Labeled<B>(val value: B)
typealias Provider<B> = (value: B) -> Labeled<B>?

fun count(providers: Collection<Provider<*>>): Int = providers.size

fun box(): String {
    val p: Provider<Int> = { Labeled(it) }
    val m: Map<String, Provider<*>> = mapOf("k" to p)
    if (m.size != 1) return "map: ${m.size}"
    val providers: List<Function1<*, Any?>> = listOf(p, { s: String -> s.length })
    if (providers.size != 2) return "list: ${providers.size}"
    if (count(m.values) != 1) return "count"
    if (p(4)?.value != 4) return "value"
    return "OK"
}
