// Nullable value classes with reference carriers read out of generic slots keep their erased
// box reference when only compared against `null`.
// Safe-call, safe-cast, and non-empty block comparisons still materialize the unbox.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Str(val value: String)

class Box<T>(val boxed: T)

fun genericEqNull(b: Box<Str?>): Boolean = b.boxed == null
fun genericNeNull(b: Box<Str?>): Boolean = b.boxed != null
fun reversedEqNull(b: Box<Str?>): Boolean = null == b.boxed
fun arrayElemEqNull(values: Array<Str?>): Boolean = values[0] == null
fun listElemNeNull(values: List<Str?>): Boolean = values[0] != null
fun safeCallEqNull(b: Box<Str?>?): Boolean = b?.boxed == null
fun safeCastEqNull(value: Any?): Boolean = (value as? Str) == null

fun box(): String {
    val nonNull = Box<Str?>(Str("ok"))
    val isNull = Box<Str?>(null)
    if (genericEqNull(nonNull)) return "fail nonNull =="
    if (!genericNeNull(nonNull)) return "fail nonNull !="
    if (reversedEqNull(nonNull)) return "fail nonNull reversed =="
    if (!genericEqNull(isNull)) return "fail isNull =="
    if (genericNeNull(isNull)) return "fail isNull !="
    if (!reversedEqNull(isNull)) return "fail isNull reversed =="
    if (!arrayElemEqNull(arrayOf(null))) return "fail array"
    if (listElemNeNull(listOf(null))) return "fail list"
    if (!safeCallEqNull(null)) return "fail safeCall null"
    if (safeCallEqNull(nonNull)) return "fail safeCall nonNull"
    if (!safeCastEqNull("other")) return "fail safeCast other"
    if (safeCastEqNull(Str("ok"))) return "fail safeCast ok"
    return "OK"
}
