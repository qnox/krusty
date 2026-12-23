// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `StringBuilder.append` returns a Java platform type (`StringBuilder!`) only on
// the JVM; Native and Wasm declare it as a plain Kotlin class, so no value there is flexible.
// WITH_STDLIB

// A conditional committed to a supertype of its platform branches is guarded where each branch
// produces its value, and the guarded conditional then has the declared type itself: the value is
// not cast back to the join and up again.

fun appendable(log: StringBuilder, flag: Boolean): Appendable =
    if (flag) log.append("a;") else log.append("b;")

fun sequence(log: StringBuilder, flag: Boolean): CharSequence =
    when {
        flag -> log.append("c;")
        else -> log.append("d;")
    }

fun declared(log: StringBuilder, flag: Boolean): CharSequence {
    val value: CharSequence = if (flag) log.append("e;") else log.append("f;")
    return value
}

fun box(): String {
    val log = StringBuilder()
    if (appendable(log, true) !== log || appendable(log, false) !== log) return "FAIL appendable"
    if (sequence(log, true) !== log || sequence(log, false) !== log) return "FAIL sequence"
    if (declared(log, true) !== log || declared(log, false) !== log) return "FAIL declared"
    if (log.toString() != "a;b;c;d;e;f;") return "FAIL log: $log"
    return "OK"
}
