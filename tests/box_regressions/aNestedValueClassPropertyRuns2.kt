OPTIONAL_JVM_INLINE_ANNOTATION value class Inner(val x: Any)
OPTIONAL_JVM_INLINE_ANNOTATION value class Outer(val inner: Inner)
class Holder {
    fun <T> pass(value: T): T = value
    fun rewrap(outer: Outer): Outer = Outer(outer.inner)
    fun make(): Outer = pass(rewrap(Outer(Inner("OK"))))
    fun read(): Any = make().inner.x
}
fun box(): String = Holder().read() as String
