import kotlin.jvm.JvmInline

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val x: Int)
class Q(val v: Any, val w: V?, val u: UInt?)

open class B
class C : B()
class P(val arg: Any, val n: Int?)

fun wider(a: P): Number { if (a.arg is Int) return a.arg as Number; return 0 }
fun nullableTarget(a: P): Int? { if (a.arg is Int) return a.arg as Int?; return 0 }
fun safe(a: P): Int? { if (a.arg is Int) return a.arg as? Int; return 0 }
fun same(a: P): C { if (a.arg is C) return a.arg as C; return C() }
fun supertype(a: P): B { if (a.arg is C) return a.arg as B; return B() }
fun nonNull(a: P): Int { if (a.n != null) return a.n as Int; return 0 }
fun repeated(a: P): Int { val x = a.arg as Int; return a.arg as Int }
fun added(a: P): Int { var s = 0; s += a.arg as Int; return s }
fun summed(a: P): Int { var s = 0; s = s + (a.arg as Int); return s }
fun valueFromAny(q: Q): V { if (q.v is V) return q.v as V; return V(1) }
fun valueFromNullable(q: Q): V { if (q.w != null) return q.w as V; return V(1) }
fun unsignedFromNullable(q: Q): UInt { if (q.u != null) return q.u as UInt; return 0u }

fun box(): String {
    val number = P(1, 2)
    val text = P(C(), null)
    if (wider(number) != 1) return "wider"
    if (nullableTarget(number) != 1) return "nullableTarget"
    if (safe(number) != 1) return "safe"
    if (same(text) !is C) return "same"
    if (supertype(text) !is C) return "supertype"
    if (nonNull(number) != 2) return "nonNull"
    if (repeated(number) != 1) return "repeated"
    if (added(number) != 1) return "added"
    if (summed(number) != 1) return "summed"
    val values = Q(V(2), V(3), 4u)
    if (valueFromAny(values).x != 2) return "valueFromAny"
    if (valueFromNullable(values).x != 3) return "valueFromNullable"
    if (unsignedFromNullable(values) != 4u) return "unsignedFromNullable"
    return "OK"
}
