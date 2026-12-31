// WITH_STDLIB
// An inlined `let` given a function value leaves the call's line forgotten: the narrowing of its
// erased result writes the line again before the cast.
class Endpoint(val path: String?)

fun resolveAll(first: Endpoint?, fallback: String, resolvePath: (String) -> String): List<String> {
    fun resolve(
        endpoint: Endpoint?,
        default: String,
    ) = endpoint?.path?.let(resolvePath) ?: default

    return listOf(resolve(first, fallback))
}

fun box(): String {
    val resolved = resolveAll(Endpoint("a"), "b") { it + "K" }
    val missing = resolveAll(null, "O") { it }
    return missing.single() + resolved.single().removePrefix("a")
}
