fun <T : Any> nonNullErased(value: Any?): T = value as T

fun box(): String = try {
    val seen: Any? = nonNullErased<Any>(null)
    "accepted"
} catch (e: NullPointerException) {
    "null pointer"
}
