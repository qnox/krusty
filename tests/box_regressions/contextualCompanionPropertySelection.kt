// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType +CompanionBlocksAndExtensions

private class Color(val value: String) {
    companion object {
        val shadowed = Color("wrong")
    }
}

private val shadowed = "O"
private companion val Color.associated: Color get() = Color("K")
private val Color.Companion.extension: Color get() = Color("!")
private val Any.extension: Color get() = Color("wrong")

private fun choose(value: String): String = value
private fun choose(value: Color): String = value.value

fun box(): String {
    val companion: Color = associated
    val extended: Color = extension
    val result = choose(shadowed) + companion.value + extended.value
    return if (result == "OK!") "OK" else result
}
