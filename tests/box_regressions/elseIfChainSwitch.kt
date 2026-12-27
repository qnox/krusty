var chainLog = ""

fun intTableSwitch(x: Int): Int =
    if (x == 1) 10
    else if (x == 2) 20
    else if (x == 3) 30
    else 40

fun intLookupSwitch(x: Int): Int =
    if (x == 0) 100
    else if (x == 1000) 200
    else 300

fun intNoElseUnit(x: Int) {
    if (x == 1) {
        chainLog += "1,"
    } else if (x == 2) {
        chainLog += "2,"
    } else if (x == 3) {
        chainLog += "3,"
    }
}

fun stmtIfSwitchWithElse(x: Int) {
    if (x == 1) {
        chainLog += "e1,"
    } else if (x == 2) {
        chainLog += "e2,"
    } else {
        chainLog += "e3,"
    }
}

fun charSwitch(c: Char): Int =
    if (c == 'a') 1
    else if (c == 'b') 2
    else 3

fun uintSwitch(u: UInt): Int =
    if (u == 1u) 11
    else if (u == 2u) 22
    else 33

fun stringSwitch(s: String): Int =
    if (s == "alpha") 1
    else if (s == "beta") 2
    else if (s == "gamma") 3
    else 4

fun orInElseIf(x: Int): Int =
    if (x == 1 || x == 2) 10
    else if (x == 3) 20
    else 30

fun parenElseIf(x: Int): Int =
    if (x == 1) 10
    else (if (x == 2) 20 else 30)

fun bracedElseIf(x: Int): Int =
    if (x == 1) 10
    else {
        if (x == 2) 20
        else if (x == 3) 30
        else 40
    }

fun mixedSubjectChain(x: Int, y: Int): Int =
    if (x == 1) 10
    else if (y == 2) 20
    else if (y == 3) 30
    else 40

fun boxedBranchSwitch(x: Int): Any {
    val r: Any = if (x == 1) "a" else if (x == 2) 2 else 3
    return r
}

fun boxedBranchNonSwitch(x: Int): Any {
    val r: Any = if (x > 1) "a" else if (x > 2) 2 else 3
    return r
}

tailrec fun tailrecElseIf(x: Int): Int {
    if (x == 0) {
        return 0
    } else if (x == 10) {
        tailrecElseIf(0)
        return 1 + tailrecElseIf(x - 1)
    } else {
        return tailrecElseIf(x - 1)
    }
}

fun box(): String {
    if (intTableSwitch(2) != 20 || intTableSwitch(9) != 40) return "FAIL intTable"
    if (intLookupSwitch(1000) != 200 || intLookupSwitch(7) != 300) return "FAIL intLookup"
    intNoElseUnit(1)
    intNoElseUnit(3)
    intNoElseUnit(9)
    stmtIfSwitchWithElse(1)
    stmtIfSwitchWithElse(9)
    if (chainLog != "1,3,e1,e3,") return "FAIL intNoElseUnit: $chainLog"
    if (charSwitch('b') != 2 || charSwitch('z') != 3) return "FAIL char"
    if (uintSwitch(2u) != 22 || uintSwitch(9u) != 33) return "FAIL uint"
    if (stringSwitch("beta") != 2 || stringSwitch("other") != 4) return "FAIL string"
    if (orInElseIf(2) != 10 || orInElseIf(3) != 20 || orInElseIf(5) != 30) return "FAIL or"
    if (parenElseIf(2) != 20 || parenElseIf(5) != 30) return "FAIL paren"
    if (bracedElseIf(1) != 10 || bracedElseIf(3) != 30 || bracedElseIf(9) != 40) return "FAIL braced"
    if (mixedSubjectChain(1, 2) != 10 || mixedSubjectChain(0, 3) != 30 || mixedSubjectChain(0, 9) != 40) return "FAIL mixed"
    if (boxedBranchSwitch(1) != "a" || boxedBranchSwitch(2) != 2 || boxedBranchSwitch(3) != 3) return "FAIL boxedSwitch"
    if (boxedBranchNonSwitch(2) != "a" || boxedBranchNonSwitch(1) != 3) return "FAIL boxedNonSwitch"
    if (tailrecElseIf(100) != 1) return "FAIL tailrec"
    return "OK"
}
