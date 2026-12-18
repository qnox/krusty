@Suppress("UNCHECKED_CAST")
fun <T> take(x: Any?): T = x as T

fun asInt(a: Any?): Int = take(a) as Int
fun asNullableInt(a: Any?): Int? = take(a) as Int?
fun asSafeInt(a: Any?): Int? = take(a) as? Int

fun box(): String {
    if (asInt(1) != 1) return "as"
    if (asNullableInt(null) != null) return "as? null"
    if (asNullableInt(2) != 2) return "nullable"
    if (asSafeInt(3) != 3) return "safe"
    if (asSafeInt("s") != null) return "safe mismatch"
    return "OK"
}
