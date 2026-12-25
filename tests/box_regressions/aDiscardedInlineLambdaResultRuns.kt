// FILE: Lambdas.kt
fun one(): Int = 1
fun two(): Long = 2L
fun multiLine(): String {
    run {
        one()
    }
    return "O"
}
fun receiver(): String {
    with("x") {
        length
    }
    return "K"
}
fun parameter(s: String): String {
    s.let {
        it.length
    }
    return s
}
fun oneLine(): String {
    run { one() }
    return ""
}
fun wide(): String {
    run { two() }
    return ""
}
fun unitEnd() {
    run {
        one()
    }
}
fun box(): String {
    unitEnd()
    return multiLine() + receiver() + parameter("") + oneLine() + wide()
}
