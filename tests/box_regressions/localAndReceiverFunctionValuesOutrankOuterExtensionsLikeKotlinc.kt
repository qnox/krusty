interface Scope
object TheScope : Scope
fun Scope.f(): String = "top-level-extension"
fun parameter(f: Scope.() -> String): String { val s: Scope = TheScope; return s.f() }
fun local(): String {
    val f: Scope.() -> String = { "local" }
    val s: Scope = TheScope
    return s.f()
}
fun safe(s: Scope?, f: Scope.() -> String): String? = s?.f()
class Host(val f: Scope.() -> String) {
    fun go(): String { val s: Scope = TheScope; return s.f() }
}
class MemberExtensions {
    fun Scope.f(): String = "member-extension"
    fun parameter(f: Scope.() -> String): String { val s: Scope = TheScope; return s.f() }
    fun localExtension(): String {
        fun Scope.f(): String = "local-extension"
        val s: Scope = TheScope
        return s.f()
    }
}
fun box(): String {
    val all = listOf(parameter { "parameter" }, local(), safe(TheScope) { "safe" },
        Host { "property" }.go(), MemberExtensions().parameter { "parameter" },
        MemberExtensions().localExtension()).joinToString()
    val want = "parameter, local, safe, property, parameter, local-extension"
    return if (all == want) "OK" else all
}
