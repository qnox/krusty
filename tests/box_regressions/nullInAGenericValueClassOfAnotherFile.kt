// A value class over an unbounded type parameter holds null in its bare value, so a function that
// takes one has no null check, whichever file declares the class.

// FILE: Values.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Any1<X>(val v: X)

OPTIONAL_JVM_INLINE_ANNOTATION
value class NonNull<X : Any>(val v: X)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Nested<X>(val v: Any1<X>)

OPTIONAL_JVM_INLINE_ANNOTATION
value class NestedNonNull<X : Any>(val v: NonNull<X>)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Bounded<X, Y : X>(val v: Y)

// FILE: Main.kt
class Holder(val held: Any1<String?>) {
    fun Any1<String?>.member(): Any? = v
}

fun ofNullable(k: Any1<String?>): Any? = k.v
fun ofString(k: Any1<String>): Any? = k.v
fun <Z> ofParameter(k: Any1<Z>): Any? = k.v
fun <Z : Any> ofNonNullParameter(k: Any1<Z>): Any? = k.v
fun ofNonNull(k: NonNull<String>): Any? = k.v
fun ofNested(k: Nested<String?>): Any? = k.v.v
fun ofNestedNonNull(k: NestedNonNull<String>): Any? = k.v.v
fun ofBounded(k: Bounded<Any?, String?>): Any? = k.v

fun box(): String {
    if (ofNullable(Any1(null)) != null) return "nullable"
    if (ofString(Any1("a")) != "a") return "string"
    if (ofParameter(Any1(null)) != null) return "parameter"
    if (ofNonNullParameter(Any1(1)) != 1) return "non-null parameter"
    if (ofNonNull(NonNull("b")) != "b") return "non-null"
    if (ofNested(Nested(Any1(null))) != null) return "nested"
    if (ofNestedNonNull(NestedNonNull(NonNull("c"))) != "c") return "nested non-null"
    if (ofBounded(Bounded<Any?, String?>(null)) != null) return "bounded"
    val holder = Holder(Any1(null))
    if (holder.held.v != null) return "held"
    if (with(holder) { held.member() } != null) return "extension"
    return "OK"
}
