// A cast to another type argument leaves the operand's declared type beside the cast type, so a
// subscript selects `get` as `receiver.get(…)` does: through the constituent that takes the key.
@Suppress("UNCHECKED_CAST")
fun box(): String {
    val byAny: Map<Any?, String> = mapOf(7L to "long", null to "null")
    val byLong = byAny as Map<Long, String>
    if (byAny[null] != "null") return "null key: ${byAny[null]}"
    if (byLong[7L] != "long") return "long key: ${byLong[7L]}"
    byAny as Map<Long, String>
    return if (byAny[null] == "null" && byAny[7L] == "long") "OK" else "fail"
}
