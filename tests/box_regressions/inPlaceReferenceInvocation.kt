class C(val v: Int) {
    fun m(x: Int) = x + v
}
fun g(x: Int) = x
fun d(x: Int = 1) = x
fun u(x: Int) {}
fun s(vararg xs: Int) = xs.sum()
fun box(): String {
    val c = C(1)
    var r = 0
    r += (::g)(1)
    r += (c::m)(2)
    r += (C::m)(c, 2)
    r += (::d)(3)
    r += (::C)(4).v
    r += (::s)(intArrayOf(1, 2))
    (::u)(1)
    return if (r == 17) "OK" else "fail: $r"
}
