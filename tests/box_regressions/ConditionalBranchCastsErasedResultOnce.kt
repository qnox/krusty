fun <V : Any> lookup(values: Map<String, V>, key: String, fallback: V): V = values[key] ?: fallback

fun pick(values: Map<String, String>, key: String, flag: Boolean): CharSequence =
    if (flag) lookup(values, key, "fallback") else "other"

fun pickNonNull(values: Map<String, String>, key: String, flag: String): CharSequence =
    if (flag == "z") values[key]!! else flag

fun pickGuarded(values: Map<String, String>, key: String, fallback: String?): CharSequence =
    if (fallback != null) lookup(values, key, fallback) else "none"

fun pickOrNull(values: Map<String, String>, key: String, fallback: String?): CharSequence? =
    if (fallback != null) lookup(values, key, fallback) else null

fun box(): String {
    val values = hashMapOf("a" to "1")
    if (pick(values, "a", true) != "1") return "FAIL hit"
    if (pick(values, "b", true) != "fallback") return "FAIL miss"
    if (pick(values, "a", false) != "other") return "FAIL else"
    if (pickNonNull(values, "a", "z") != "1") return "FAIL bang"
    if (pickNonNull(values, "a", "w") != "w") return "FAIL bang else"
    if (pickGuarded(values, "a", "d") != "1") return "FAIL guarded"
    if (pickGuarded(values, "a", null) != "none") return "FAIL guarded else"
    if (pickOrNull(values, "b", "d") != "d") return "FAIL nullable"
    if (pickOrNull(values, "a", null) != null) return "FAIL nullable else"
    return "OK"
}
