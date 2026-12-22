interface Scope
object O : Scope {
    fun f(x: String) = "member:$x"
    fun <T> h() = "generic-member"
}
fun Scope.g(x: String) = "top:$x"
fun qualified(f: Scope.(Int) -> String) = O.f("x")
fun expression(s: Scope, g: Scope.(Int) -> String) = s.g("x")
fun safe(s: Scope?, g: Scope.(Int) -> String) = s?.g("x")
fun named(f: Scope.(String) -> String) = O.f(x = "x")
fun explicitTypeArguments(h: Scope.() -> String) = O.h<Int>()
fun applicable(f: Scope.(String) -> String) = O.f("x")
fun box(): String {
    val wrong: Scope.(Int) -> String = { "wrong:$it" }
    val all = listOf(
        qualified(wrong), expression(O, wrong), safe(O, wrong), named { "wrong:$it" },
        explicitTypeArguments { "wrong" }, applicable { "value:$it" },
    ).joinToString()
    return if (all == "member:x, top:x, top:x, member:x, generic-member, value:x") "OK" else all
}
