// A defaulted parameter whose type parameter is bounded by a value class is that value class's box
// on the `$default` stub, and a call from another file supplies and omits it consistently.
// FILE: Library.kt
package vcbounds
OPTIONAL_JVM_INLINE_ANNOTATION
value class IW(val v: Int)
OPTIONAL_JVM_INLINE_ANNOTATION
value class LW(val v: Long)
OPTIONAL_JVM_INLINE_ANNOTATION
value class SW(val v: String)
@Suppress("UNCHECKED_CAST")
fun <T : IW> intBound(fixed: T, other: T = IW(2) as T): Int = fixed.v + other.v
@Suppress("UNCHECKED_CAST")
fun <T : LW> longBound(other: T = LW(3L) as T): Long = other.v
@Suppress("UNCHECKED_CAST")
fun <T : SW> referenceBound(other: T = SW("r") as T): String = other.v
class Host<T : IW>(private val fallback: T) {
    fun member(given: T = fallback, n: Int = 1): Int = given.v + n
}

// FILE: Use.kt
package vcbounds
fun box(): String {
    val joined = "" + intBound(IW(1)) + intBound(IW(1), IW(5)) + longBound<LW>() +
        longBound(LW(4L)) + referenceBound<SW>() + referenceBound(SW("s")) +
        Host(IW(10)).member() + Host(IW(10)).member(IW(20), 2)
    return if (joined == "3634rs1122") "OK" else joined
}
