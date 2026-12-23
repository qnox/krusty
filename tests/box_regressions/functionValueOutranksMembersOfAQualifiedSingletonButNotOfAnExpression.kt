interface Scope
object TheScope : Scope { fun f(): String = "member" }
class Plain : Scope { fun f(): String = "member" }
interface Holder { companion object : Scope { fun f(): String = "member" } }
fun qualified(f: Scope.() -> String): String = TheScope.f()
fun expression(f: Scope.() -> String): String { val s = TheScope; return s.f() }
fun instance(f: Scope.() -> String): String = Plain().f()
fun companion(f: Scope.() -> String): String = Holder.f() + "/" + Holder.Companion.f()
fun box(): String {
    val all = listOf(qualified { "var" }, expression { "var" }, instance { "var" },
        companion { "var" }).joinToString()
    return if (all == "var, member, member, var/var") "OK" else all
}
