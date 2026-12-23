// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `StringBuilder.append` returns a Java platform type (`StringBuilder!`) only on
// the JVM; Native and Wasm declare it as a plain Kotlin class, so no value there is flexible.
// WITH_STDLIB

// A conditional committed to exactly `Any` is checked once on its merged value, where any other
// declared type reaches each branch.

fun returned(log: StringBuilder, flag: Boolean): Any = if (flag) log.append("a;") else log.append("b;")

fun selected(log: StringBuilder, flag: Boolean): Any =
    when {
        flag -> log.append("c;")
        else -> log.append("d;")
    }

fun mixed(log: StringBuilder, flag: Boolean): Any = if (flag) log.append("e;") else "text"

fun thrown(log: StringBuilder, flag: Boolean): Any = if (flag) log.append("f;") else throw IllegalStateException()

fun declared(log: StringBuilder, flag: Boolean): Any {
    val value: Any = if (flag) log.append("g;") else log.append("h;")
    return value
}

fun box(): String {
    val log = StringBuilder()
    if (returned(log, true) !== log || returned(log, false) !== log) return "FAIL returned"
    if (selected(log, true) !== log || selected(log, false) !== log) return "FAIL selected"
    if (mixed(log, true) !== log || mixed(log, false) != "text") return "FAIL mixed"
    if (thrown(log, true) !== log) return "FAIL thrown"
    if (declared(log, true) !== log || declared(log, false) !== log) return "FAIL declared"
    if (log.toString() != "a;b;c;d;e;f;g;h;") return "FAIL log: $log"
    return "OK"
}
