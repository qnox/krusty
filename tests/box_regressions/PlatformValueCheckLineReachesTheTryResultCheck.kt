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

fun sourceLocalCheckedLater(name: String): Optional<out Any> =
    try {
        val value =
            if (name.isEmpty()) {
                StringBuilder().append("p")
                System.getProperty(name)
            } else {
                System.getProperty(name)
            }
        label(value)
        Optional.of(value)
    } catch (_: IllegalStateException) {
        Optional.empty<Any>()
    }

fun box(): String {
    if (sourceLocalCheckedLater("user.dir").isEmpty) return "source local"

    if (declaredAfterAPlatformArgument("user.dir").isEmpty) return "declared"
    if (statementOverAPlatformArgument("user.dir").isEmpty) return "statement"
    return "OK"
}
