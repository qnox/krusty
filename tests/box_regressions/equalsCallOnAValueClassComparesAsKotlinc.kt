// An `equals` call on an unsigned value or a value class takes kotlinc's specialized comparison.

// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Other(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val value: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class MaybeName(val value: String?)

fun <T> pass(value: T): T = value

fun unsignedClasses(a: UByte, b: UShort, c: UInt, d: ULong): Boolean =
    a.equals(a) && c.equals(c) && d.equals(d) && !a.equals(b) && !c.equals(d) &&
        !pass(c).equals(pass(d)) && c.equals(pass(c))

fun sameClass(a: Count, b: Count, n: Name, m: Name, x: MaybeName, y: MaybeName): Boolean =
    a.equals(b) && a.equals(pass(b)) && pass(a).equals(b) && n.equals(m) && x.equals(y)

fun otherValues(a: Count, b: Other, c: UInt, i: Int, n: Name, s: String): Boolean =
    a.equals(b) || a.equals(i) || c.equals(i) || c.equals(a) || n.equals(s)

fun nullableArgument(a: Count, b: Count?, c: UInt, d: UInt?, n: Name, m: Name?, x: MaybeName, y: MaybeName?): Boolean =
    a.equals(b) && c.equals(d) && n.equals(m) && x.equals(y)

fun nullableReceiver(a: Count?, b: Count, c: UInt?, d: UInt, n: Name?, m: Name): Boolean? =
    if (a?.equals(b) == true && c?.equals(d) == true) n?.equals(m) else a?.equals(b)

fun literal(c: UInt, d: ULong): Boolean = c.equals(1u) && d.equals(1uL) && !c.equals(1uL) && 1u.equals(c)

fun nothing(a: Count, c: UInt, n: Name): Boolean = a.equals(null) || c.equals(null) || n.equals(null)

fun boxedByType(n: Name?, a: Any, count: () -> Count, counts: List<Count>): Boolean =
    (a as Count).equals(n) || n?.equals(count()) == true ||
        count().equals(n) || counts[0].equals(n)

fun box(): String {
    val one = Count(1)
    val name = Name("a")
    val maybe = MaybeName(null)
    if (!unsignedClasses(1u, 1u, 1u, 1uL)) return "unsigned"
    if (!sameClass(one, Count(1), name, Name("a"), maybe, MaybeName(null))) return "same"
    if (otherValues(one, Other(1), 1u, 1, name, "a")) return "other"
    if (!nullableArgument(one, one, 1u, 1u, name, name, maybe, maybe)) return "nullable argument"
    if (nullableArgument(one, null, 1u, null, name, null, maybe, null)) return "null argument"
    if (nullableReceiver(one, one, 1u, 1u, name, name) != true) return "nullable receiver"
    if (nullableReceiver(null, one, null, 1u, null, name) != null) return "null receiver"
    if (!literal(1u, 1uL)) return "unsigned literal"
    if (nothing(one, 1u, name)) return "null literal"
    if (boxedByType(null, one, { one }, listOf(one))) return "boxed by type"
    if (boxedByType(name, one, { one }, listOf(one))) return "boxed by type against a name"
    return "OK"
}
