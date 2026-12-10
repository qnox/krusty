// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

private class Color(val value: String) {
    companion object
}

private val Color.Companion.validColor: Color get() = Color("O")
private val Any.unrelatedColor: Color get() = Color("K")

fun box(): String {
    val companion: Color = validColor
    val unrelated: Color = unrelatedColor
    return companion.value + unrelated.value
}
