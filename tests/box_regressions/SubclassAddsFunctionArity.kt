// A subclass that becomes a function of another arity than its superclass, and overrides the
// superclass's own: each call reaches the most derived body of its arity.
open class A : (Int) -> String {
    override fun invoke(p: Int): String = "a" + (p + 1)
    open fun member(): String = "A"
}
class B : A(), () -> String {
    override fun invoke(p: Int): String = "b" + (p + 10)
    override fun invoke(): String = "B"
    override fun member(): String = "b"
}
fun box(): String {
    val unary: (Int) -> String = B()
    val nullary: () -> String = B()
    val base: A = B()
    if (unary(1) != "b11") return "fail unary"
    if (nullary() != "B") return "fail nullary"
    if (base.member() != "b") return "fail member through the base"
    return "OK"
}
