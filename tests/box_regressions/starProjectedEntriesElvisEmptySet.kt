// WITH_STDLIB
// `emptySet()` takes its element type from the entries of a star-projected map, so the call's type
// argument and its result have to name the same type for a dependency call to be accepted.

fun labels(config: Map<String, Any?>): String {
    val entries = (config["Labels"] as? Map<*, *>)?.entries ?: emptySet()
    var result = ""
    for ((key, value) in entries) result += "$key=$value;"
    return result
}

fun box(): String {
    val present = labels(mapOf("Labels" to mapOf("a" to "b")))
    val absent = labels(mapOf())
    return if (present == "a=b;" && absent == "") "OK" else "FAIL: $present $absent"
}
