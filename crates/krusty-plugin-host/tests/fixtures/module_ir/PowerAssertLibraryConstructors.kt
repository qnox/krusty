package powerassert

fun digits(): Regex = Regex("[0-9]+")

fun shown(): String {
    val missing = NotImplementedError("later")
    val unexplained = NotImplementedError()
    return digits().pattern + " " + missing.message + " " + unexplained.message
}

fun box(): String {
    val text = shown()
    return try {
        assert(text.length == 0)
        "no failure"
    } catch (failure: AssertionError) {
        text + "\n" + failure.message
    }
}
