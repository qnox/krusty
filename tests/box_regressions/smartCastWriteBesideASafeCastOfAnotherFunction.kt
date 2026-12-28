// A smart cast written into an `Any` field is the operand itself. A safe cast in another function
// that happens to number its temporary like this function's parameter must not change that.
OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxedId(val id: String)

fun safeCastValueClass(x: Any): BoxedId? = x as? BoxedId

class Holder {
    var anyField: Any = ""

    fun writeValueAsAny(x: Any) {
        if (x is BoxedId) anyField = x
    }
}

fun box(): String {
    val holder = Holder()
    holder.writeValueAsAny(BoxedId("v"))
    if (holder.anyField != BoxedId("v")) return "Fail 1"
    if (safeCastValueClass(holder.anyField)?.id != "v") return "Fail 2"
    return "OK"
}
