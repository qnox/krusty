// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
fun box(): String {
    val total = 1 + 1
    var message = ""
    try {
        require(total == 3)
    } catch (e: IllegalArgumentException) {
        message = "${e.message}"
    }
    val expected = "\nrequire(total == 3)\n        |     |\n        |     false\n        2\n"
    return if (message == expected) "OK" else "FAIL: $message"
}
