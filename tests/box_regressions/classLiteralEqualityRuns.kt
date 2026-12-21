// FILE: Lib.kt
package store

class Pair(val a: Int) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other == null || this::class != other::class) return false
        return a == (other as Pair).a
    }
    override fun hashCode(): Int = a
}

fun same(a: Any, b: Any) = a::class == b::class
fun literal(a: Any) = a::class == String::class
fun primitives(x: Int, y: Long) = x::class == y::class
fun primitiveLiteral(x: Int) = x::class != Int::class
fun branch(a: Any, b: Any): Int {
    if (a::class ==
        b::class) return 1
    return 0
}
fun boundPrimitive(x: Int) = x::class
fun boundString(x: String) = x::class
fun <T : Any> boundGeneric(x: T) = x::class
fun boundNotNull(x: String?) = x!!::class
inline fun <reified T, reified U> sameReified() = T::class == U::class
inline fun <reified T> isReified(x: Any) = x::class != T::class
fun reifiedSame() = sameReified<String, Int>()
fun reifiedDiffers() = isReified<String>("a")
// FILE: Main.kt
import store.*
var touches = 0
fun touchedInt(): Int { touches++; return 1 }
fun boundPrimitiveEffect() = touchedInt()::class
fun box(): String {
    if (Pair(1) != Pair(1)) return "pair"
    if (!same("a", "b") || same("a", 1)) return "same"
    if (!literal("a") || literal(1)) return "literal"
    if (primitives(1, 2L) || primitiveLiteral(3)) return "primitive"
    if (branch(1, 2) != 1 || branch(1, "") != 0) return "branch"
    if (!sameReified<String, String>() || isReified<String>("b")) return "reified"
    if (boundPrimitive(1) != Int::class || boundString("") != String::class) return "bound"
    if (boundPrimitiveEffect() != Int::class || touches != 1) return "effect"
    return "OK"
}
