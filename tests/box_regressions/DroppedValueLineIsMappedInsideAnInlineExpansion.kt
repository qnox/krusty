// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the line rows of the implicit not-null check are JVM bytecode.

import java.util.Collections

class Log {
    val parts = StringBuilder()

    fun add(value: String): StringBuilder = parts.append(value)
}

inline fun checked(log: Log, value: String): List<String> {
    log.add(value)
    return Collections.singletonList(log.parts.toString())
}

fun callerOfInline(log: Log): List<String> {
    val first = checked(log, "a")
    val second = checked(log, "b")
    return first + second
}

fun box(): String {
    val result = callerOfInline(Log())
    return if (result == listOf("a", "ab")) "OK" else "fail: $result"
}
