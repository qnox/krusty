OPTIONAL_JVM_INLINE_ANNOTATION value class Inlined(val value: Int)
interface A {
    val property: Inlined?
    val property2: Inlined
    fun foo(): Inlined?
    fun foo2(): Inlined
}
class B : A {
    override val property: Nothing? = null
    override val property2: Nothing
        get() = throw Throwable("OK")
    override fun foo(): Nothing? = null
    override fun foo2(): Nothing = throw Throwable("OK")
}
fun box(): String {
    val a: A = B()
    if (a.property != null) return "property"
    if (a.foo() != null) return "foo"
    try {
        return "property2 returned " + a.property2.value
    } catch (e: Throwable) {
        if (e.message != "OK") return "property2 threw " + e
    }
    try {
        return "foo2 returned " + a.foo2().value
    } catch (e: Throwable) {
        if (e.message != "OK") return "foo2 threw " + e
    }
    return "OK"
}
