fun testBreak(str: String): String {
    var s = ""
    for (i in 1..3) {
        s += if (i < 2) str else break
    }
    return s
}

fun testContinue(): String {
    var s = "OK"
    for (i in 1..3) {
        s = s + if (i < 2) "" else continue
    }
    return s
}

fun box(): String = if (testBreak("OK") == "OK" && testContinue() == "OK") "OK" else "F"
