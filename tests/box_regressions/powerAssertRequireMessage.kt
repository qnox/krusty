// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
fun checkTotal(total: Int) {
    require(total == 3)
}

fun box(): String {
    var message = ""
    try {
        checkTotal(2)
    } catch (e: IllegalArgumentException) {
        message = "${e.message}"
    }
    val expected = "\nrequire(total == 3)\n        |     |\n        |     false\n        2\n"
    return if (message == expected) "OK" else "FAIL: $message"
}
