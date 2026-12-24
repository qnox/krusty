open class B1 {
    open fun foo(x: Int = 1): Int = x
}
open class B2 : B1() {
    override fun foo(x: Int): Int = x + 10
}
interface A {
    fun foo(x: Int = 2): Int
}
open class C : B2(), A {
    final override fun foo(x: Int): Int = x + 100
}
fun box(): String {
    val c = C()
    val a: A = c
    return if (a.foo() == 102 && c.foo() == 101) "OK" else "fail"
}
