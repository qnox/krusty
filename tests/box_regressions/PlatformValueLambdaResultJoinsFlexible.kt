// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `StringBuilder.append` returns a Java platform type (`StringBuilder!`) only on
// the JVM; Native and Wasm declare it as a plain Kotlin class, so no value there is flexible.
// WITH_STDLIB

// Lambdas that return a platform value and `Unit` join at the flexible `Any!`, as kotlinc infers it,
// so the platform value is not checked for `null` where the lambda produces it.

inline fun <R> pick(first: () -> R, second: () -> R, useFirst: Boolean): R =
    if (useFirst) first() else second()

fun statement(log: StringBuilder, useFirst: Boolean) {
    pick({ log.append("first;") }, { Unit }, useFirst)
}

fun result(log: StringBuilder, useFirst: Boolean): Any? {
    val value = pick({ log.append("first;") }, { Unit }, useFirst)
    return value
}

fun box(): String {
    val log = StringBuilder()
    statement(log, true)
    statement(log, false)
    if (log.toString() != "first;") return "FAIL statement: $log"
    if (result(log, true) !== log) return "FAIL result"
    if (result(log, false) != Unit) return "FAIL unit result"
    return "OK"
}
