// WITH_STDLIB
// Calling a function-typed property of a generic class gives the result at the call site's type.
class L<T>(val f: () -> T)
class M<A, B>(val f: (A) -> B, val a: A)
class H<T>(val g: (T) -> T)
class R<T>(val h: Int.() -> T)
class V<T>(var f: () -> T)
class Box<T>(private val f: () -> T) { fun twice(): T = f() }
open class Base<T>(val f: () -> T)
class Sub : Base<Int>({ 20 }) { fun plus() = f() + 1 }
object Holder { val l = L<Long> { 40L } }
val top = L<Char> { 'a' }
fun g(h: H<String>) = "${h.g("z")} "
fun <T> generic(x: L<T>): T = x.f()
fun <T : Number> bounded(x: L<T>) = x.f().toInt() + 1
fun safe(x: L<Int>?) = x?.f?.invoke()
fun safeCall(x: L<Int>?) = x?.f()
fun ext(r: R<Int>) = r.h(4) + 1
fun inside(x: L<Int>) = with(x) { f() + 1 }
fun box(): String {
    val x = L<Int> { 8 }
    val b = M({ it: Int -> it + 1 }, 2)
    val v = V<Double> { 1.5 }
    val got = listOf(
        x.f() + 1, x.f() * 2, 1 + x.f(), (x.f)() + 1, x.f.invoke() + 1, x.f() > 2,
        b.f(b.a) + 1, g(H<String> { it }), H<Int> { it }.g(3) - 1, v.f() * 2,
        Sub().plus(), Holder.l.f() + 2, top.f() + 1, generic(x), bounded(x),
        safe(x), safeCall(x), safeCall(null), ext(R<Int> { this }), inside(x),
        H<String> { it + it }.g("ab").length, Box { 3 }.twice() + 1, -x.f(), x.f().coerceAtLeast(9),
    ).joinToString()
    val expected = "9, 16, 9, 9, 9, true, 4, z , 2, 3.0, 21, 42, b, 8, 9, 8, 8, null, 5, 9, 4, 4, -8, 9"
    return if (got == expected) "OK" else "fail: $got"
}
