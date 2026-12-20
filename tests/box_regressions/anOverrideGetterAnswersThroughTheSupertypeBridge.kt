OPTIONAL_JVM_INLINE_ANNOTATION value class Z(val x: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class S(val x: String)
interface Generic<T> { val p: T }
interface NullableGeneric<T> { val p: T? }
interface Nullable { val p: Z? }
interface Top { val p: Any }
open class Base<T>(open val p: T)
class OverGeneric : Generic<Z> { override val p: Z get() = Z(1) }
class OverNullableGeneric : NullableGeneric<Z> { override val p: Z get() = Z(2) }
class OverNullable : Nullable { override val p: Z get() = Z(3) }
class StoredOverNullable : Nullable { override val p: Z = Z(0) }
class OverTop : Top { override val p: Z get() = Z(4) }
class NullableOverGeneric : Generic<Z?> { override val p: Z? get() = null }
class ReferenceOverGeneric : Generic<S> { override val p: S get() = S("5") }
class OverClass : Base<Z>(Z(0)) { override val p: Z get() = Z(6) }
class Entry(val k: Int, val v: Int) : Map.Entry<Z, Z> {
    override val key: Z get() = Z(k)
    override val value: Z get() = Z(v)
}
abstract class KeyedEntry(val k: Int) : Map.Entry<Z, Z> { override val key: Z get() = Z(k) }
class ValuedEntry(k: Int) : KeyedEntry(k) { override val value: Z get() = Z(k + 1) }
fun box(): String {
    val generic: Generic<Z> = OverGeneric()
    val nullableGeneric: NullableGeneric<Z> = OverNullableGeneric()
    val nullable: Nullable = OverNullable()
    val top: Top = OverTop()
    val entry: Map.Entry<Z, Z> = Entry(7, 8)
    val result = "" + generic.p.x + nullableGeneric.p?.x + nullable.p?.x + (top.p as Z).x +
        OverGeneric().p.x + NullableOverGeneric().p + ReferenceOverGeneric().p.x +
        (OverClass() as Base<Z>).p.x + OverClass().p.x + entry.key.x + entry.value.x + Entry(9, 0).key.x +
        (StoredOverNullable() as Nullable).p?.x
    val valued: Map.Entry<Z, Z> = ValuedEntry(1)
    val entries = "" + valued.key.x + valued.value.x + ValuedEntry(3).value.x
    return if (result == "12341null5667890" && entries == "124") "OK" else result
}
