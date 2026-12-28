// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: checks where the JVM asserts a Java method's result not null.
// A Java result assigned to a non-null variable is asserted at the assignment. A later read of the
// variable is not asserted again.
fun String.shout(): String = uppercase()

fun length(text: CharSequence): Int = text.length

fun receiver(source: java.lang.StringBuilder): String {
    var text: String = ""
    text = source.toString()
    return text.shout()
}

fun argument(source: java.lang.StringBuilder): Int {
    var text: CharSequence = ""
    text = source.toString()
    return length(text)
}

fun assignedLater(source: java.lang.StringBuilder): String {
    val text: String
    text = source.toString()
    return text.shout()
}

fun box(): String {
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    val source = java.lang.StringBuilder("ab")
    if (receiver(source) != "AB") return "receiver"
    if (argument(source) != 2) return "argument"
    if (assignedLater(source) != "AB") return "assigned later"
    return "OK"
}
