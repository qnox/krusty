@JvmInline
value class Id(val value: Int)

// A nullable value class whose carrier is a primitive is a box here, and `as Any` casts it to a
// type that has no null.
fun asAny(id: Id?): Any = id as Any

fun box(): String = try {
    asAny(null)
    "accepted"
} catch (e: NullPointerException) {
    "null pointer"
}
