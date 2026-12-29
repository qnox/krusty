inline fun <reified E : Throwable> swallow(block: () -> Nothing) {
    try {
        block()
    } catch (ignore: E) {
    } finally {
    }
}

inline fun <reified T : Throwable> caught(block: () -> Nothing): String =
    try {
        swallow<T>(block)
        "Y"
    } catch (throwable: Throwable) {
        "N"
    }

fun box(): String {
    val results = caught<Exception> { throw Exception() } +
        caught<IllegalStateException> { throw IllegalArgumentException() } +
        caught<Throwable> { throw Throwable() }
    return if (results == "YNY") "OK" else "fail: $results"
}
