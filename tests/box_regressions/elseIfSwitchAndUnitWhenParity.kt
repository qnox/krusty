enum class Mode {
    First,
    Second,
}

var sink = ""

fun chainedIntReturn(x: Int): Int {
    if (x == 1) {
        return 10
    } else if (x == 20) {
        return 200
    } else {
        return -1
    }
}

fun chainedDenseExpression(x: Int): String =
    if (x == 1) "one"
    else if (x == 2) "two"
    else if (x == 3) "three"
    else "other"

fun chainedString(s: String): Int =
    if (s == "alpha") 1
    else if (s == "beta") 2
    else if (s == "gamma") 3
    else 4

fun chainedStatement(x: Int) {
    if (x == 1) {
        sink = "first"
    } else if (x == 2) {
        sink = "second"
    }
}

fun mixedSubjects(x: Int, y: Int): String =
    if (x == 1) "x1"
    else if (y == 2) "y2"
    else "other"

fun bracedElseIf(x: Int): String =
    if (x == 1) "one"
    else { if (x == 2) "two" else "other" }

fun exhaustiveUnitValue(m: Mode): String {
    val u: Unit = when (m) {
        Mode.First -> {}
        Mode.Second -> {}
    }
    return if (u == Unit) "OK" else "FAIL"
}

fun emptyWhenStmt(): String {
    when {}
    return "OK"
}

fun box(): String {
    if (chainedIntReturn(1) != 10 || chainedIntReturn(20) != 200 || chainedIntReturn(3) != -1) {
        return "chainedIntReturn"
    }
    if (chainedDenseExpression(2) != "two" || chainedDenseExpression(9) != "other") {
        return "chainedDenseExpression"
    }
    if (chainedString("beta") != 2 || chainedString("delta") != 4) {
        return "chainedString"
    }
    chainedStatement(1)
    if (sink != "first") return "chainedStatement1"
    chainedStatement(2)
    if (sink != "second") return "chainedStatement2"
    chainedStatement(9)
    if (sink != "second") return "chainedStatement9"
    if (mixedSubjects(1, 2) != "x1" || mixedSubjects(0, 2) != "y2") {
        return "mixedSubjects"
    }
    if (bracedElseIf(2) != "two") return "bracedElseIf"
    if (exhaustiveUnitValue(Mode.Second) != "OK") return "exhaustiveUnitValue"
    return emptyWhenStmt()
}
