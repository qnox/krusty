// FILE: log.kt
var l = ""

fun log(a: String) {
    l += a + ";"
}

// FILE: lib.kt
val first = run {
    log("first")
    1
}

fun call(): Int = 2

val second = run {
    log("second")
    2
}

// FILE: main.kt
fun box(): String {
    log("S")
    if (l != "S;") return "before any access: $l"
    if (call() != 2) return "call"
    if (l != "S;first;second;") return "after the function call: $l"
    if (first + second != 3) return "values"
    if (l != "S;first;second;") return "after the reads: $l"
    return "OK"
}
