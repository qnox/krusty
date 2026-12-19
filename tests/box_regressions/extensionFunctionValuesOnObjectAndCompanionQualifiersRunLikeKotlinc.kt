interface Scope { val tag: String
    companion object : Scope { override val tag = "companion" } }
object TheScope : Scope { override val tag = "object" }
fun <R> scope(block: Scope.() -> R): R = TheScope.block()
fun local(): String { val f: Scope.() -> String = { tag + "-local" }; return TheScope.f() }
fun nullable(x: Scope?, f: Scope.() -> String): String? = x?.f()
fun withLambda(f: Scope.(() -> String) -> String): String = TheScope.f { "lam" }
fun companion(f: Scope.() -> String): String = Scope.f() + "/" + Scope.Companion.f()
fun box(): String {
    val all = listOf(
        scope { tag }, local(), nullable(TheScope) { tag } ?: "null",
        nullable(null) { tag } ?: "null", withLambda { it() + tag },
        companion { tag },
    ).joinToString()
    return if (all == "object, object-local, object, null, lamobject, companion/companion") "OK" else all
}
