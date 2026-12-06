fun <T : Any> accepts(value: Any?): String {
    val kept: T = value as T
    return "accepted"
}

fun box(): String = try {
    accepts<Any>(null)
} catch (e: NullPointerException) {
    "null pointer"
}
