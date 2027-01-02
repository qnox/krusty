interface I { fun f(): String; val p: Int }
enum class E1 : I {
    X { override fun f() = "O"; override val p = 1 },
    Y { override fun f() = "K"; override val p = 2 }
}
enum class E2(val v: String) : I {
    A("a"), B("b");
    override fun f() = v
    override val p = 0
}
enum class E3 {
    P { override fun h() = "O" },
    Q { override fun h() = "K" };
    abstract fun h(): String
}

interface GenericMem<T> {
    fun m(t: T): List<T>
    val v: T
    val String.len: Int
    fun Int.ext(x: String): Int
    fun <U> id(x: U): U
}
enum class E4 : GenericMem<String> {
    A {
        override fun m(t: String) = listOf(t)
        override val v = "ok"
        override val String.len: Int get() = length
        override fun Int.ext(x: String) = this + x.length
        override fun <U> id(x: U) = x
    }
}

fun box(): String {
    if (E2.A.f() + E2.B.f() != "ab") return "fail E2"
    if (E1.X.p + E1.Y.p != 3) return "fail E1"
    if (E1.X.f() + E1.Y.f() != "OK") return "fail E1 f"
    if (E3.P.h() + E3.Q.h() != "OK") return "fail E3"
    if (E4.A.m(E4.A.v) != listOf("ok")) return "fail E4 m"
    if (with(E4.A) { "abcd".len + 1.ext("xy") } != 7) return "fail E4 ext"
    if (E4.A.id("ok") != "ok") return "fail E4 id"
    return "OK"
}
