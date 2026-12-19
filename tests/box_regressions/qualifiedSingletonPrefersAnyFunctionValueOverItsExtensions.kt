interface Scope
object TheScope : Scope { val g: Scope.() -> String = { "member-property" } }
fun Scope.f(): String = "top-level-extension"
val f: Scope.() -> String = { "top-level-property" }
fun qualified(): String = TheScope.f()
fun expression(): String { val s: Scope = TheScope; return s.f() }
fun memberProperty(g: Scope.() -> String): String = TheScope.g()
fun localExtension(f: Scope.() -> String): String {
    fun Scope.f(): String = "local-extension"
    val s: Scope = TheScope
    return s.f() + "/" + TheScope.f()
}
fun box(): String {
    val all = listOf(qualified(), expression(), memberProperty { "var" },
        localExtension { "var" }).joinToString()
    val want = "top-level-property, top-level-extension, var, local-extension/var"
    return if (all == want) "OK" else all
}
