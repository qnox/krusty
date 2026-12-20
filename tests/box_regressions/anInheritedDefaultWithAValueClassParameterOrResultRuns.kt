interface IFoo<T : IFoo<T>> {
    fun foo(t: T): String = t.bar()
    fun bar(): String
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Z(val x: Int) : IFoo<Z> { override fun bar(): String = "OK" }
interface X<T> {
    operator fun plus(n: Int): T
    fun next(): T = this + 1
}
OPTIONAL_JVM_INLINE_ANNOTATION value class A(val value: Int) : X<A> {
    override operator fun plus(n: Int) = A(value + n)
}
fun box(): String {
    if (Z(1).foo(Z(2)) != "OK") return "fail foo"
    val res = A(1).next()
    return if (res.value == 2) "OK" else "FAIL $res"
}
