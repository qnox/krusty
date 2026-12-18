sealed class S {
    data object A : S()
    data object B : S()
    data class P(val n: Int) : S()
}
data object TopLevel
fun render(a: Any): String = a.toString()
fun box(): String {
    if (render(S.A) != "A") return "f1:" + render(S.A)
    if (render(S.B) != "B") return "f2:" + render(S.B)
    if (render(S.P(3)) != "P(n=3)") return "f3:" + render(S.P(3))
    if (render(TopLevel) != "TopLevel") return "f4:" + render(TopLevel)
    return "OK"
}
