// A library inline function's generic result is read at the call's type, so a scalar one is unboxed
// even when nothing consumes it.
fun <T> id(t: T): T = t
fun d01() { run { id(1) } }
fun d03() { run { id("a") } }
fun d04(s: Boolean) { run { if (s) return@run 2; id(1) } }
fun d06(x: Int?) { x?.let { it } }
fun d07() { with(1) { id(this) } }
fun d08() { 1.let { id(it) } }
fun d09() { run { arrayOf(1)[0] } }
fun d10() { run<Int?> { id(null) } }
fun d12() { repeat(1) { id(1) } }
fun d13(x: Int) { x.also { id(it) } }
fun d14() { run { id(true) }; run { id('a') }; run { id(1.0) } }
fun d15() { run { 1 }; run { 2L } }
fun d18() { run { id(1L) }; run { id(2f) } }
fun d19(s: Boolean) { if (s) run { id(1) } else run { id(2) } }
fun d20() { try { run { id(1) } } catch (e: Exception) { } }

fun box(): String {
    d01()
    d03()
    d04(true)
    d04(false)
    d06(1)
    d07()
    d08()
    d09()
    d10()
    d12()
    d13(1)
    d14()
    d15()
    d18()
    d19(true)
    d19(false)
    d20()
    return "OK"
}
