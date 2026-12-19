import kotlin.reflect.*

val topVal: Int = 1
var topVar: Int = 2

class Holder(val v: Int, var m: Int)

fun dispatch(p: KProperty1<Holder, Int>, mp: KMutableProperty1<Holder, Int>, h: Holder): Int {
    val f: () -> Int = ::topVal
    val kp: KProperty0<Int> = ::topVal
    return f() + kp() + (::topVal)() + (::topVar)() + (Holder::v)(h) + (Holder::m)(h) + p(h) + mp(h)
}

fun box(): String {
    val total = dispatch(Holder::v, Holder::m, Holder(10, 20))
    return if (total == 65) "OK" else "fail: $total"
}
