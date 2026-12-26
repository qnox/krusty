// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `java.lang.String::class.java` is a JVM class literal.
fun appendClass(sb: StringBuilder) {
    sb.appendLine(java.lang.String::class.java)
}

fun box(): String {
    val sb = StringBuilder()
    appendClass(sb)
    return if (sb.toString().contains("java.lang.String")) "OK" else "Fail"
}
