// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
// A null cast to a non-null function type fails as a null cast to any other non-null type does,
// and a value that is no function fails as a value of another type.
fun asAction(value: Any?): () -> String = value as () -> String
fun asNullableAction(value: Any?): (() -> String)? = value as (() -> String)?

fun box(): String {
    if (asAction({ "action" })() != "action") return "valid"
    if (asNullableAction(null) != null) return "nullable"
    try { asAction("text"); return "accepted text" }
    catch (expected: ClassCastException) {}
    try { asAction(null); return "accepted null" }
    catch (expected: NullPointerException) {}
    return "OK"
}
