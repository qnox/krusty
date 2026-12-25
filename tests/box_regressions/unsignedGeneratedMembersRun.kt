// The native backend renders a packaged value class under its simple name (`V(u=…)`), as the
// JVM does, so both backends pass every check.

package t

fun f(u: UInt, s: String) = "a${u}b$s"
data class D(val u: UInt, val n: UInt?)
OPTIONAL_JVM_INLINE_ANNOTATION value class V(val u: UInt)
OPTIONAL_JVM_INLINE_ANNOTATION value class Raw(val i: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class Tag(val raw: Raw)
OPTIONAL_JVM_INLINE_ANNOTATION value class W(val u: ULong?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Text(val s: String?)
class P(val u: UInt)
class Q(val u: UInt?)
class S(val s: String) {
    constructor(u: UInt) : this(u.toString())
}

fun box(): String {
    if (V(UInt.MAX_VALUE).toString() != "V(u=4294967295)") return "V.toString"
    if (V(1u) != V(1u) || V(1u) == V(2u)) return "V.equals"
    if (V(5u).hashCode() != 5) return "V.hashCode"
    if (W(ULong.MAX_VALUE).toString() != "W(u=18446744073709551615)") return "W.toString"
    if (W(null).hashCode() != 0 || W(3uL) != W(3uL) || W(3uL).u != 3uL) return "W"
    if (Text(null).s != null || Text("a") != Text("a")) return "Text"
    if (Tag(Raw(1)) != Tag(Raw(1)) || Tag(Raw(1)) == Tag(Raw(2))) return "Tag.equals"
    if (D(UInt.MAX_VALUE, 3u).toString() != "D(u=4294967295, n=3)") return "D.toString"
    if (D(1u, 2u).hashCode() != 33) return "D.hashCode"
    if (D(1u, null).hashCode() != 31) return "D.hashCode null"
    if (f(UInt.MAX_VALUE, "x") != "a4294967295bx") return "template"
    if (P(3u).u != 3u || Q(null).u != null || S(4u).s != "4") return "constructors"
    return "OK"
}
