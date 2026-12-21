OPTIONAL_JVM_INLINE_ANNOTATION value class Label(val text: String)
open class Owned(val id: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class OwnedId(val id: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class MaybeLabel(val text: String?)
OPTIONAL_JVM_INLINE_ANNOTATION value class MaybeCount(val count: Int?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Anything(val value: Any?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Slot<T>(val value: T)
OPTIONAL_JVM_INLINE_ANNOTATION value class Present<T : Owned>(val value: T)
OPTIONAL_JVM_INLINE_ANNOTATION value class Chained<T : U, U : Owned>(val value: T)
OPTIONAL_JVM_INLINE_ANNOTATION value class Cells(val cells: IntArray)
OPTIONAL_JVM_INLINE_ANNOTATION value class MaybeCells(val cells: IntArray?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Wrapped(val inner: MaybeLabel)
OPTIONAL_JVM_INLINE_ANNOTATION value class Count(val count: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class OwnedValues(val values: Array<OwnedId>)
OPTIONAL_JVM_INLINE_ANNOTATION value class OwnedRefs(val values: Array<Owned>?)
OPTIONAL_JVM_INLINE_ANNOTATION value class MaybeCountBox(val inner: Count?)
OPTIONAL_JVM_INLINE_ANNOTATION value class NestedBox(val inner: MaybeCountBox)
fun box(): String {
    if (MaybeCount(null).hashCode() != 0) return "nullable Int"
    if (MaybeLabel(null).hashCode() != 0) return "nullable String"
    if (MaybeCells(null).hashCode() != 0) return "nullable array"
    if (OwnedRefs(null).hashCode() != 0) return "nullable reference array"
    if (NestedBox(MaybeCountBox(null)).hashCode() != 0) return "nested boxed hash"
    val n: Any = NestedBox(MaybeCountBox(Count(1)))
    if (n != NestedBox(MaybeCountBox(Count(1)))) return "nested boxed equals"
    if (Slot<Any?>(null).hashCode() != 0) return "generic"
    val owned = Owned(7)
    val chained: Any = Chained<Owned, Owned>(owned)
    if (chained != Chained<Owned, Owned>(owned)) return "bound chain equals"
    if (chained.hashCode() != owned.hashCode()) return "bound chain hash"
    val a: Any = Anything("x")
    if (a != Anything("x")) return "equals"
    if (a == Anything(null)) return "not equals"
    val w: Any = Wrapped(MaybeLabel("y"))
    if (w != Wrapped(MaybeLabel("y"))) return "nested"
    return "OK"
}
