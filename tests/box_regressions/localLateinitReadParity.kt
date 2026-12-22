fun readPlainLateinit(flag: Boolean): String {
    lateinit var s: String
    if (flag) s = "plain"
    return s
}

fun readPlainAnyLateinit(flag: Boolean): Any {
    lateinit var a: Any
    if (flag) a = "plainAny"
    return a
}

fun readUninitializedPlain(): String {
    lateinit var u: String
    return try {
        u
    } catch (e: RuntimeException) {
        "caughtPlain"
    }
}

fun readCapturedOutside(flag: Boolean): String {
    lateinit var s: String
    val init = { s = "capOut" }
    if (flag) init()
    return s
}

fun readCapturedAnyOutside(flag: Boolean): Any {
    lateinit var a: Any
    val init = { a = "capAnyOut" }
    if (flag) init()
    return a
}

fun readCapturedInsideLambda(flag: Boolean): String {
    lateinit var s: String
    val reader = { s }
    if (flag) s = "capIn"
    return reader()
}

fun readCapturedAnyInsideLambda(flag: Boolean): Any {
    lateinit var a: Any
    val reader = { a }
    if (flag) a = "capAnyIn"
    return reader()
}

fun readUninitializedCaptured(): String {
    lateinit var u: String
    val reader = { u }
    return try {
        reader()
    } catch (e: RuntimeException) {
        "caughtCap"
    }
}

fun discardPlainAndCaptured(flag: Boolean): String {
    lateinit var p: String
    if (flag) p = "dp"
    try {
        p
    } catch (e: RuntimeException) {
        // Ignore
    }
    lateinit var c: String
    val init = { c = "dc" }
    if (flag) init()
    try {
        c
    } catch (e: RuntimeException) {
        // Ignore
    }
    return if (flag) p + ":" + c else "none"
}

fun box(): String {
    if (readPlainLateinit(true) != "plain") return "FAIL 1"
    if (readPlainAnyLateinit(true) != "plainAny") return "FAIL 2"
    if (readUninitializedPlain() != "caughtPlain") return "FAIL 3"
    if (readCapturedOutside(true) != "capOut") return "FAIL 4"
    if (readCapturedAnyOutside(true) != "capAnyOut") return "FAIL 5"
    if (readCapturedInsideLambda(true) != "capIn") return "FAIL 6"
    if (readCapturedAnyInsideLambda(true) != "capAnyIn") return "FAIL 7"
    if (readUninitializedCaptured() != "caughtCap") return "FAIL 9"
    if (discardPlainAndCaptured(true) != "dp:dc") return "FAIL 10"
    if (discardPlainAndCaptured(false) != "none") return "FAIL 11"
    return "OK"
}
