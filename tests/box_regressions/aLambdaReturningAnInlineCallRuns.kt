// FILE: Nested.kt
fun one(): Int = 1
fun add(a: Int, b: Int): Int = a + b
fun nestedValue(): Int {
    val x = run { run { one() } }
    return x
}
fun nestedStatement(): String {
    run {
        run { one() }
    }
    return "O"
}
fun nestedUnitEnd() {
    run { run { one() } }
}
fun innerMultiLine(): Int {
    val x = run {
        run {
            one()
        }
    }
    return x
}
fun receivers(s: String): Int {
    val n = s.let { it.run { length } }
    return n
}
fun spans(): Int {
    val x = run {
        add(1,
            2)
    }
    return x
}
fun box(): String {
    nestedUnitEnd()
    val sum = nestedValue() + innerMultiLine() + receivers("ab") + spans()
    return if (sum == 7) nestedStatement() + "K" else "$sum"
}
