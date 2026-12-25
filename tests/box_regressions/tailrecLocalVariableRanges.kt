tailrec infix fun Int.unitTail(x: Int) {
    if (x == 0) return
    val xx = x - 1
    return 1 unitTail xx
}

tailrec infix fun Int.unitNoReturn(x: Int) {
    if (x == 0) return
    val xx = x - 1
    1 unitNoReturn xx
}

tailrec fun fUnitBreak(x: Int, acc: IntArray) {
    val xx = x - 1
    if (x > 0) return fUnitBreak(xx, acc)
    acc[0] = xx
}

tailrec fun fInt(acc: Int, x: Int): Int {
    if (x <= 0) return acc
    val xx = x - 1
    return fInt(acc + 1, xx)
}

tailrec fun fIntElse(x: Int): Int {
    val xx = x - 1
    return if (x == 0) xx else fIntElse(xx)
}

tailrec infix fun Int.infixStep(x: Int): Int {
    if (x == 0) return this
    val xx = x - 1
    return (this + 1) infixStep xx
}

fun doWhileReferencedAndUnreferenced(n: Int): Int {
    var i = n
    var sum = 0
    do {
        val unusedInCond = i * 2
        val usedInCond = i - 1
        sum += unusedInCond
        i = usedInCond
    } while (usedInCond > 0)
    return sum
}

fun box(): String {
    1 unitTail 5
    1 unitNoReturn 5
    val acc = intArrayOf(0)
    fUnitBreak(5, acc)
    if (acc[0] != -1) return "fail fUnitBreak: ${acc[0]}"
    if (fInt(0, 5) != 5) return "fail fInt"
    if (fIntElse(5) != -1) return "fail fIntElse"
    if ((10 infixStep 5) != 15) return "fail infixStep"
    if (doWhileReferencedAndUnreferenced(4) != 20) return "fail doWhile"
    return "OK"
}
