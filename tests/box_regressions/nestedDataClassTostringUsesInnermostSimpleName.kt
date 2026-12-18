sealed class S {
    data class P(val n: Int) : S()
    data class Q(val a: Int, val b: String) : S()
}
data class Top(val n: Int)
fun box(): String {
    if (S.P(3).toString() != "P(n=3)") return S.P(3).toString()
    if (S.Q(1, "x").toString() != "Q(a=1, b=x)") return S.Q(1, "x").toString()
    if (Top(1).toString() != "Top(n=1)") return Top(1).toString()
    return "OK"
}
