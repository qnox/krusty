// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the null checks and their line rows are JVM bytecode.

import java.util.Optional

fun label(s: String): String = s

fun declaredAfterAPlatformArgument(name: String): Optional<out Any> =
    try {
        val label = label(System.getProperty(name))
        Optional.of(label)
    } catch (_: IllegalStateException) {
        Optional.empty<Any>()
    }

fun statementOverAPlatformArgument(name: String): Optional<out Any> =
    try {
        label(System.getProperty(name))
        Optional.of(name)
    } catch (_: IllegalStateException) {
        Optional.empty<Any>()
    }

fun box(): String {
    if (declaredAfterAPlatformArgument("user.dir").isEmpty) return "declared"
    if (statementOverAPlatformArgument("user.dir").isEmpty) return "statement"
    return "OK"
}
