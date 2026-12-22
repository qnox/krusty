inline val Int.twice get() = this.toLong() + 1L

fun testCases(a: Int): Int {
    val sameLine = when (a.twice) { 0L -> 1; else -> 2 }
    val diffLine = when (a.twice) {
        0L -> 1
        else -> 2
    }
    val twoBranch = when (a.twice) {
        0L -> 1
        2L -> 2
        else -> 3
    }
    val withSubject = when (val s = a.twice) {
        0L -> 1
        else -> s.toInt()
    }
    val nonInline = when (a.toLong()) {
        0L -> 1
        else -> 2
    }
    val multiline = when (
        a.twice
    ) {
        0L -> 1
        else -> 2
    }
    return sameLine + diffLine + twoBranch + withSubject + nonInline + multiline
}

fun box(): String = if (testCases(0) == 11) "OK" else "Fail"
