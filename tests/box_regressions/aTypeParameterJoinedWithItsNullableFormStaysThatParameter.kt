fun <T : Any> either(first: T?, second: T?): T? {
    val value = first ?: second
    if (value != null) return value
    return null
}

fun <T : Any> cached(first: T?, second: T?): T? {
    val value by lazy {
        (first ?: second)?.let { return@lazy it }
        null
    }
    return value
}

fun <T> chosen(flag: Boolean, value: T, other: T?): T? {
    val result = if (flag) value else other
    return result
}

fun box(): String {
    val first = either(null, "O") ?: "fail"
    val second = cached("K", null) ?: "fail"
    val third = chosen(true, "", null) ?: "fail"
    return first + second + third
}
