interface A {
    fun foo(foo: Any? = "A"): String
}
interface B {
    fun foo(foo: Any? = "B"): String
}
open class B2 : B {
    override fun foo(foo: Any?): String = "B2:$foo"
}
open class C : B2(), A {
    final override fun foo(foo: Any?): String = "C:$foo"
}
fun box(): String {
    val c = C()
    val a: A = c
    return if (a.foo() == "C:A" && c.foo() == "C:B") "OK" else "fail"
}
