private var traceLog = ""

fun appendLog(entry: String) {
    traceLog += entry
}

inline fun <T> idInline(x: T): T {
    appendLog("id($x);")
    return x
}

inline fun boolInline(x: Boolean): Boolean {
    appendLog("b($x);")
    return x
}

fun consumeLog(): String {
    val result = traceLog
    traceLog = ""
    return result
}

fun testShortCircuitAndNegation(flag: Boolean, n: Int): String {
    val andVal = flag && idInline(true)
    val orVal = !flag || boolInline(true)
    val nested = !flag || idInline(true) && (boolInline(false) || idInline(true))
    val notVal = !idInline(false)
    val doubleNot = !!idInline(true)
    val notEq = !(flag == idInline(true))
    val eqDirect = flag == idInline(true)
    val ltDirect = n < idInline(2)

    while (flag && boolInline(false)) {
        return "LOOP1"
    }
    while (!idInline(true)) {
        return "LOOP2"
    }
    while (idInline(false)) {
        return "LOOP3"
    }

    if (!andVal || !orVal || !nested || !notVal || !doubleNot || notEq || !eqDirect || !ltDirect) {
        return "FAIL_FLAGS"
    }
    return "OK"
}

fun box(): String {
    val res = testShortCircuitAndNegation(true, 1)
    val log = consumeLog()
    val expected =
        "id(true);b(true);id(true);b(false);id(true);id(false);id(true);id(true);id(true);id(2);b(false);id(true);id(false);"
    if (res != "OK" || log != expected) {
        return "FAIL:$res:$log"
    }
    return "OK"
}
