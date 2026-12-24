interface A {
    fun foo(x: Int = 1): Int
}
interface B {
    fun foo(x: Int = 2): Int
}
interface A2 : A {
    override fun foo(x: Int): Int = x
}
interface B2 : B {
    override fun foo(x: Int): Int = x
}
class C : A2, B2 {
    override fun foo(x: Int): Int = x + 10
}
fun box(): String = if (C().foo() == 11) "OK" else "fail"
