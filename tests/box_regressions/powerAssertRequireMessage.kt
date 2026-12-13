// WITH_POWER_ASSERT
// WITH_STDLIB
fun box(): String {
    val total = 1 + 1
    try {
        require(total == 3)
    } catch (e: IllegalArgumentException) {
        val message = e.message ?: return "FAIL: no message"
        return if (message.contains("require(total == 3)") && message.contains("total")) "OK" else "FAIL: $message"
    }
    return "FAIL: no exception"
}
