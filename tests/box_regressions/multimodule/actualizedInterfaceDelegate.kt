// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: common.kt
interface Formatter {
    var prefix: String
    fun format(suffix: String): String
}

expect interface ExpectedFormatter : Formatter {
    override var prefix: String
    override fun format(suffix: String): String
}

class ForwardingFormatter(private val formatter: ExpectedFormatter) : Formatter by formatter

// MODULE: platform()()(common)
// FILE: platform.kt
actual typealias ExpectedFormatter = PlatformFormatter

interface PlatformFormatter : Formatter

class SimpleFormatter : PlatformFormatter {
    override var prefix = ""
    override fun format(suffix: String) = prefix + suffix
}

fun box(): String {
    val formatter = ForwardingFormatter(SimpleFormatter())
    formatter.prefix = "O"
    return formatter.format("K").takeIf { formatter.prefix == "O" } ?: "getter"
}
