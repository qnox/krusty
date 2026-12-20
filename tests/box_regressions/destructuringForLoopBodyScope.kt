// WITH_STDLIB

operator fun Int.component1(): Int = this
operator fun Int.component2(): Int = this * 10

fun iteratorBodyLocals(): Int {
    var acc = 0
    for ((x, y) in listOf(1 to 2, 3 to 4)) {
        val sum = x + y
        val prod = x * y
        acc += sum + prod
    }
    return acc
}

fun shadowHeaderBindings(): String {
    var out = ""
    for ((x, y) in listOf("a" to "b", "c" to "d")) {
        val x = "$x:$y"
        out += "[$x]"
    }
    return out
}

fun withIndexBodyLocals(): String {
    var out = ""
    for ((i, v) in listOf("p", "q").withIndex()) {
        val entry = "$i=$v"
        out += "($entry)"
    }
    return out
}

fun countedRangeBodyLocals(): Int {
    var acc = 0
    for ((a, b) in 1..2) {
        val combined = a + b
        acc += combined
    }
    return acc
}

fun box(): String {
    val iter = iteratorBodyLocals()
    if (iter != 24) return "fail-iter:$iter"

    val shadow = shadowHeaderBindings()
    if (shadow != "[a:b][c:d]") return "fail-shadow:$shadow"

    val indexed = withIndexBodyLocals()
    if (indexed != "(0=p)(1=q)") return "fail-withIndex:$indexed"

    val range = countedRangeBodyLocals()
    if (range != 33) return "fail-range:$range"

    return "OK"
}
